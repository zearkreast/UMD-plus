//! Threads posts, read from the JSON a post's own page carries.
//!
//! The engine has no reader for Threads. In some countries threads.com shows
//! a signed-out visitor nothing at all -- every address, a share link's
//! included, answers with the login page -- so the page is asked for with the
//! Threads session the browser lends, when it lends one.
//!
//! The media addresses on the page are the CDN's own and need no session:
//! only the page does.
//!
//! An account's page is read as a list of its posts, from its media tab and
//! then page by page as the web app scrolls it. Every request is made with
//! the user's own account, so the reading is slow and capped the way
//! Instagram's is (`instagram::Budget`): a restriction cannot be undone.

use std::sync::Mutex as StdMutex;
use std::time::Duration;

use regex::Regex;
use serde_json::Value;

use crate::bridge::{self, protocol::under_domain, Site};
use crate::error::{AppError, AppResult};
use crate::model::{FormatKind, MediaFormat, MediaKind, MediaMetadata, PlatformId, TrackSummary, WatermarkSupport};
use crate::settings::Settings;
use crate::log_warn;

use super::instagram::{jitter, now, Budget, Depth};

pub const PROVIDER_ID: &str = "threads";

const TITLE_CHARS: usize = 80;

/// The web app's own id, which its requests carry in `X-IG-App-ID`.
const WEB_APP_ID: &str = "238260118697367";

/// Posts per page after the first: what the web app asks for as it scrolls.
const PAGE_SIZE: u64 = 12;

/// Pages per reading, the account's own page included: some 110 posts.
const PAGES_PER_READING: usize = 10;

/// The wait before each further page, plus up to `PAGE_JITTER_MS` more.
const PAGE_DELAY: Duration = Duration::from_secs(6);
const PAGE_JITTER_MS: u64 = 4_000;

/// Downloads of posts, each of which reads the post's page first: one at a
/// time, `DOWNLOAD_GAP` plus up to `DOWNLOAD_JITTER_MS` apart.
const DOWNLOAD_GAP: Duration = Duration::from_secs(5);
const DOWNLOAD_JITTER_MS: u64 = 3_000;

static BUDGET: StdMutex<Budget> = StdMutex::new(Budget::new(40, 150));
static DOWNLOADS: StdMutex<Budget> = StdMutex::new(Budget::new(60, 300));
static DOWNLOAD_TURN: tokio::sync::Mutex<Option<std::time::Instant>> = tokio::sync::Mutex::const_new(None);
static READING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Warnings the interface explains (see `MediaPreviewCard`).
pub const WARN_SIGN_IN: &str = "threadsSignIn";
pub const WARN_PARTIAL: &str = "threadsPartial";
pub const WARN_PAUSED: &str = "threadsPaused";

/// What a threads.com address is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Address {
    /// A post, by its code.
    Post(String),
    /// A share link, which names its post only by where it redirects.
    Share,
    /// An account's page.
    Profile(String),
    /// Any other page: the feed, a search, the login page.
    Page,
}

fn is_code(value: &str) -> bool {
    (1..=64).contains(&value.len()) && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn is_name(value: &str) -> bool {
    (1..=30).contains(&value.len()) && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
}

fn on_threads(host: &str) -> bool {
    under_domain(host, "threads.com") || under_domain(host, "threads.net")
}

/// The kind of page `url` is, or `None` when it is not on Threads.
pub fn address(url: &str) -> Option<Address> {
    let parsed = reqwest::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || !on_threads(parsed.host_str()?) {
        return None;
    }
    let segments: Vec<&str> = parsed
        .path_segments()
        .map(|segments| segments.filter(|segment| !segment.is_empty()).collect())
        .unwrap_or_default();
    let account = |segment: &str| segment.strip_prefix('@').filter(|name| is_name(name)).map(str::to_ascii_lowercase);
    let post = |code: &str| if is_code(code) { Address::Post(code.to_string()) } else { Address::Page };
    Some(match segments.as_slice() {
        [user, "post", code, ..] if account(user).is_some() => post(code),
        ["t", code, ..] => post(code),
        ["share", link, ..] if is_code(link) => Address::Share,
        [user] | [user, "replies" | "media" | "reposts"] => account(user).map_or(Address::Page, Address::Profile),
        _ => Address::Page,
    })
}

/// Read `url` as a Threads post, or an account's posts as a list; `None` for
/// an address that is not Threads'.
pub async fn analyze(url: &str, settings: &Settings, depth: Depth) -> AppResult<Option<MediaMetadata>> {
    match address(url) {
        None => Ok(None),
        Some(Address::Page) => Err(AppError::NotAPost(format!("{url} is not a Threads post"))),
        Some(Address::Profile(name)) => read_profile(url, &name, settings, depth).await.map(Some),
        Some(Address::Post(_) | Address::Share) => read_post(url, settings).await.map(Some),
    }
}

fn session(settings: &Settings) -> Option<String> {
    bridge::site_cookie_header(settings, Site::Threads, "https://www.threads.com/")
}

/// The address asked for: always on threads.com, where the session's cookies
/// are kept and threads.net redirects to anyway. A share link keeps its query,
/// a post drops it.
fn request_url(url: &str) -> Option<String> {
    let mut parsed = reqwest::Url::parse(url).ok()?;
    parsed.set_host(Some("www.threads.com")).ok()?;
    let _ = parsed.set_scheme("https");
    parsed.set_fragment(None);
    if address(url) != Some(Address::Share) {
        parsed.set_query(None);
    }
    Some(parsed.to_string())
}

/// Whether a page the request ended on is the login page, which is what
/// Threads redirects every address to for a visitor it shows nothing to.
fn is_login(url: &reqwest::Url) -> bool {
    let path = url.path();
    path.starts_with("/login") || path.starts_with("/accounts/login")
}

async fn read_post(url: &str, settings: &Settings) -> AppResult<MediaMetadata> {
    read_post_as(url, settings, session(settings)).await
}

/// A page of Threads as the browser would open it, and where it ended up.
/// The login page is the sign-in wall, whatever was asked for.
async fn open_page(settings: &Settings, address: &str, cookie: Option<&str>) -> AppResult<(reqwest::Url, String)> {
    let client = crate::net::client(settings)?;
    let mut request = client
        .get(address)
        .header(reqwest::header::ACCEPT, "text/html,application/xhtml+xml")
        .header("Sec-Fetch-Dest", "document")
        .header("Sec-Fetch-Mode", "navigate")
        .header("Sec-Fetch-Site", "none");
    if let Some(cookie) = cookie {
        request = request.header(reqwest::header::COOKIE, cookie);
    }
    let response = request.send().await?;
    let landed = response.url().clone();
    let status = response.status().as_u16();
    if is_login(&landed) {
        return Err(AppError::ThreadsSignIn {
            detail: format!("{address} redirected to the login page"),
            session_tried: cookie.is_some(),
        });
    }
    if status == 404 {
        return Err(AppError::NotFound { status, detail: format!("Threads has nothing at {address}") });
    }
    if !(200..300).contains(&status) {
        return Err(AppError::from_status(status, format!("Threads answered {address} with {status}")));
    }
    Ok((landed, response.text().await?))
}

async fn read_post_as(url: &str, settings: &Settings, cookie: Option<String>) -> AppResult<MediaMetadata> {
    let address = request_url(url).ok_or_else(|| AppError::InvalidUrl(url.to_string()))?;
    let (landed, html) = open_page(settings, &address, cookie.as_deref()).await?;
    let code = match self::address(landed.as_str()) {
        Some(Address::Post(code)) => code,
        _ => {
            return Err(AppError::NotAPost(format!("{address} led to {landed}, which is not a post")));
        }
    };
    let post = find_post(&html, &code).ok_or_else(|| AppError::NotFound {
        status: 404,
        detail: format!("the page of {code} did not carry the post; it may have been deleted"),
    })?;
    read(&post, url)
}

// -- an account's posts ---------------------------------------------------------

fn take_request() -> bool {
    BUDGET.lock().map(|mut budget| budget.take(now())).unwrap_or(false)
}

fn pause_requests() {
    if let Ok(mut budget) = BUDGET.lock() {
        budget.pause(now());
    }
}

fn paused_error() -> AppError {
    AppError::Forbidden {
        status: 429,
        detail: "Threads is being given a rest after too many requests; try again in a few hours".into(),
    }
}

/// Wait for this download's turn to read a Threads post; any other address
/// goes at once. As `instagram::pace_download`, whose rules these are.
pub async fn pace_download(url: &str, interrupted: impl Fn() -> bool) -> AppResult<()> {
    if address(url).is_none() {
        return Ok(());
    }
    let mut last_start = DOWNLOAD_TURN.lock().await;
    let gap = DOWNLOAD_GAP + jitter(DOWNLOAD_JITTER_MS);
    loop {
        if interrupted() {
            return Err(AppError::Canceled);
        }
        if BUDGET.lock().map(|budget| budget.paused(now())).unwrap_or(false) {
            return Err(paused_error());
        }
        let spaced = last_start.is_none_or(|at| at.elapsed() >= gap);
        if spaced && DOWNLOADS.lock().map(|mut budget| budget.take(now())).unwrap_or(false) {
            *last_start = Some(std::time::Instant::now());
            return Ok(());
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// How the web app asks for the posts after the ones its page came with.
#[derive(Debug, Clone, PartialEq)]
struct NextPage {
    doc_id: String,
    variables: Value,
    dtsg: String,
    lsd: String,
}

#[derive(Debug, Default)]
struct PostsPage {
    posts: Vec<Value>,
    cursor: Option<String>,
    more: bool,
}

async fn read_profile(url: &str, name: &str, settings: &Settings, depth: Depth) -> AppResult<MediaMetadata> {
    read_profile_as(url, name, settings, depth, session(settings)).await
}

async fn read_profile_as(
    url: &str,
    name: &str,
    settings: &Settings,
    depth: Depth,
    cookie: Option<String>,
) -> AppResult<MediaMetadata> {
    let _one_at_a_time = READING.lock().await;
    if !take_request() {
        return Err(paused_error());
    }
    let page_url = format!("https://www.threads.com/@{name}/media");
    let (_, html) = open_page(settings, &page_url, cookie.as_deref()).await?;
    let first = posts_in_page(&html);
    let query = next_page_query(&html);
    let mut posts = first.posts;
    let mut warnings: Vec<String> = Vec::new();

    if depth == Depth::Full && first.more {
        match (&cookie, &query) {
            (None, _) => warnings.push(WARN_SIGN_IN.into()),
            (Some(_), None) => warnings.push(WARN_PARTIAL.into()),
            (Some(cookie), Some(query)) => {
                let mut cursor = first.cursor;
                let mut pages = 1;
                while let Some(after) = cursor.take() {
                    if pages >= PAGES_PER_READING {
                        warnings.push(WARN_PARTIAL.into());
                        break;
                    }
                    tokio::time::sleep(PAGE_DELAY + jitter(PAGE_JITTER_MS)).await;
                    if !take_request() {
                        warnings.push(WARN_PAUSED.into());
                        break;
                    }
                    match next_page(settings, cookie, &page_url, query, &after).await {
                        Ok(page) => {
                            pages += 1;
                            posts.extend(page.posts);
                            if page.more {
                                cursor = page.cursor;
                            }
                        }
                        Err(err) => {
                            log_warn!("threads", "stopped paging the account: {err}");
                            pause_requests();
                            warnings.push(WARN_PAUSED.into());
                        }
                    }
                }
            }
        }
    }

    let entries = listed_entries(&posts);
    if entries.is_empty() {
        return Err(AppError::Unsupported("no photos or videos were found on this account".into()));
    }
    let owner = posts.iter().find(|post| text(post, "/user/username").as_deref() == Some(name));
    Ok(listing(name, owner, entries, warnings, url))
}

/// The posts a page or an answer carries under `mediaData`, and where the
/// next page starts.
fn posts_in(value: &Value) -> Option<PostsPage> {
    let media = find_key(value, "mediaData")?;
    let posts = media
        .get("edges")
        .and_then(Value::as_array)?
        .iter()
        .filter_map(|edge| edge.pointer("/node/thread_items").and_then(Value::as_array))
        .flat_map(|items| items.iter().filter_map(|item| item.get("post")).cloned())
        .collect();
    Some(PostsPage {
        posts,
        cursor: text(media, "/page_info/end_cursor"),
        more: media.pointer("/page_info/has_next_page").and_then(Value::as_bool).unwrap_or(false),
    })
}

fn posts_in_page(html: &str) -> PostsPage {
    data_blocks(html)
        .filter(|block| block.contains("\"mediaData\""))
        .filter_map(|block| serde_json::from_str::<Value>(block).ok())
        .find_map(|root| posts_in(&root))
        .unwrap_or_default()
}

fn find_key<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Object(map) => map.get(key).or_else(|| map.values().find_map(|child| find_key(child, key))),
        Value::Array(items) => items.iter().find_map(|child| find_key(child, key)),
        _ => None,
    }
}

/// The query the media tab was loaded with, which takes a cursor for the
/// pages after it, and the two tokens a request of the web app carries.
fn next_page_query(html: &str) -> Option<NextPage> {
    static QUERY: once_cell::sync::Lazy<Regex> = once_cell::sync::Lazy::new(|| {
        Regex::new(r#"(?s)"queryID":"(\d+)","variables":(\{[^{}]*\}).{0,400}?"queryName":"BarcelonaProfileMediaTabDirectQuery""#)
            .expect("valid pattern")
    });
    static DTSG: once_cell::sync::Lazy<Regex> =
        once_cell::sync::Lazy::new(|| Regex::new(r#""DTSGInitialData",\[\],\{"token":"([^"]+)""#).expect("valid pattern"));
    static LSD: once_cell::sync::Lazy<Regex> =
        once_cell::sync::Lazy::new(|| Regex::new(r#""LSD",\[\],\{"token":"([^"]+)""#).expect("valid pattern"));

    let query = QUERY.captures(html)?;
    Some(NextPage {
        doc_id: query[1].to_string(),
        variables: serde_json::from_str(&query[2]).ok()?,
        dtsg: DTSG.captures(html)?[1].to_string(),
        lsd: LSD.captures(html)?[1].to_string(),
    })
}

fn cookie_value<'a>(cookie: &'a str, name: &str) -> Option<&'a str> {
    cookie.split(';').map(str::trim).find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
}

fn form(fields: &[(&str, &str)]) -> String {
    fields
        .iter()
        .map(|(key, value)| format!("{key}={}", urlencoding::encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

/// The page after `after`, asked for as the web app asks when it is scrolled.
async fn next_page(settings: &Settings, cookie: &str, referer: &str, query: &NextPage, after: &str) -> AppResult<PostsPage> {
    let mut variables = query.variables.clone();
    if let Some(map) = variables.as_object_mut() {
        map.insert("first".into(), PAGE_SIZE.into());
        map.insert("after".into(), after.into());
    }
    let variables = variables.to_string();
    let body = form(&[
        ("fb_dtsg", &query.dtsg),
        ("lsd", &query.lsd),
        ("doc_id", &query.doc_id),
        ("variables", &variables),
        ("fb_api_req_friendly_name", "BarcelonaProfileMediaTabDirectQuery"),
        ("server_timestamps", "true"),
    ]);
    let client = crate::net::client(settings)?;
    let response = client
        .post("https://www.threads.com/graphql/query")
        .header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(reqwest::header::COOKIE, cookie)
        .header(reqwest::header::ORIGIN, "https://www.threads.com")
        .header(reqwest::header::REFERER, referer)
        .header("X-IG-App-ID", WEB_APP_ID)
        .header("X-FB-LSD", &query.lsd)
        .header("X-CSRFToken", cookie_value(cookie, "csrftoken").unwrap_or_default())
        .header("X-FB-Friendly-Name", "BarcelonaProfileMediaTabDirectQuery")
        .header("Sec-Fetch-Site", "same-origin")
        .header("Sec-Fetch-Mode", "cors")
        .header("Sec-Fetch-Dest", "empty")
        .body(body)
        .send()
        .await?;
    let status = response.status().as_u16();
    if is_login(response.url()) {
        return Err(AppError::ThreadsSignIn { detail: "the next page redirected to the login page".into(), session_tried: true });
    }
    let text = response.text().await.unwrap_or_default();
    if !(200..300).contains(&status) {
        return Err(AppError::from_status(status, format!("Threads answered the next page with {status}")));
    }
    let answer: Value = serde_json::from_str(text.trim_start_matches("for (;;);"))
        .map_err(|err| AppError::Parse(format!("the next page was not JSON: {err}")))?;
    if answer.get("errors").is_some_and(|errors| errors.as_array().is_some_and(|list| !list.is_empty())) {
        return Err(AppError::Parse(format!("the next page was refused: {}", answer["errors"])));
    }
    posts_in(&answer).ok_or_else(|| AppError::Parse("the next page had no posts in it".into()))
}

/// The posts as rows of the list: a carousel's items each on a row of their
/// own, named by `img_index`, since a row is downloaded by its address alone.
/// What a row would download is read again then, so it carries no formats.
fn listed_entries(posts: &[Value]) -> Vec<MediaMetadata> {
    let mut seen = std::collections::HashSet::new();
    let mut rows = Vec::new();
    for post in posts {
        let Ok(read) = read(post, "https://www.threads.com/") else {
            continue;
        };
        if !seen.insert(read.canonical_url.clone()) {
            continue;
        }
        let items = if read.entries.is_empty() {
            vec![MediaMetadata { url: read.canonical_url.clone(), ..read }]
        } else {
            read.entries
                .iter()
                .enumerate()
                .map(|(index, entry)| {
                    let address = format!("{}?img_index={}", read.canonical_url, index + 1);
                    MediaMetadata { url: address.clone(), canonical_url: address, ..entry.clone() }
                })
                .collect()
        };
        rows.extend(items.into_iter().map(|row| MediaMetadata { formats: Vec::new(), ..row }));
    }
    rows
}

/// The account's posts in the shape the engine gives a playlist, so the list,
/// its picking, its folder and subscribing to it all work as they do there.
fn listing(name: &str, owner: Option<&Value>, entries: Vec<MediaMetadata>, warnings: Vec<String>, requested_url: &str) -> MediaMetadata {
    let tracks = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| TrackSummary {
            position: index as u32 + 1,
            title: entry.title.clone(),
            artists: name.to_string(),
            duration_sec: entry.duration_sec,
            url: Some(entry.canonical_url.clone()),
        })
        .collect();
    let full_name = owner.and_then(|owner| text(owner, "/user/full_name"));
    let profile_url = format!("https://www.threads.com/@{name}");
    let post = Post {
        url: requested_url.to_string(),
        canonical_url: profile_url,
        title: full_name.map_or_else(|| format!("@{name}"), |full| format!("{full} (@{name})")),
        creator: Some(name.to_string()),
        description: None,
        upload_date: None,
        like_count: None,
        has_audio: true,
    };
    MediaMetadata {
        media_kind: MediaKind::Gallery,
        thumbnail_url: owner
            .and_then(|owner| text(owner, "/user/profile_pic_url"))
            .or_else(|| entries.iter().find_map(|entry| entry.thumbnail_url.clone())),
        entry_count: Some(entries.len() as u32),
        listing: true,
        warnings,
        tracks,
        entries,
        ..blank(&post)
    }
}

/// The JSON blocks a Threads page carries its data in.
fn data_blocks(html: &str) -> impl Iterator<Item = &str> {
    html.split("<script").skip(1).filter_map(|rest| {
        let (tag, body) = rest.split_once('>')?;
        if !tag.contains("data-sjs") {
            return None;
        }
        body.split_once("</script>").map(|(json, _)| json)
    })
}

/// The post `code` names, out of everything the page carries: replies,
/// quoted posts and suggestions are posts too, each with a code of its own.
fn find_post(html: &str, code: &str) -> Option<Value> {
    let needle = format!("\"code\":\"{code}\"");
    data_blocks(html)
        .filter(|block| block.contains(&needle))
        .filter_map(|block| serde_json::from_str::<Value>(block).ok())
        .find_map(|root| find_node(&root, code).cloned())
}

fn find_node<'a>(value: &'a Value, code: &str) -> Option<&'a Value> {
    match value {
        Value::Object(map) => {
            let is_post = map.get("code").and_then(Value::as_str) == Some(code) && map.contains_key("media_type");
            if is_post {
                return Some(value);
            }
            map.values().find_map(|child| find_node(child, code))
        }
        Value::Array(items) => items.iter().find_map(|child| find_node(child, code)),
        _ => None,
    }
}

/// What a post says about itself, shared by each of its items.
struct Post {
    url: String,
    canonical_url: String,
    title: String,
    creator: Option<String>,
    description: Option<String>,
    upload_date: Option<String>,
    like_count: Option<u64>,
    has_audio: bool,
}

fn text(value: &Value, pointer: &str) -> Option<String> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

fn number(value: &Value, key: &str) -> Option<u64> {
    let value = value.get(key)?;
    value.as_u64().or_else(|| value.as_str()?.trim().parse().ok())
}

fn title_from(caption: Option<&str>, creator: Option<&str>, code: &str) -> String {
    let line = caption.and_then(|caption| caption.lines().map(str::trim).find(|line| !line.is_empty()));
    match (line, creator) {
        (Some(line), _) if line.chars().count() > TITLE_CHARS => {
            format!("{}...", line.chars().take(TITLE_CHARS - 3).collect::<String>().trim_end())
        }
        (Some(line), _) => line.to_string(),
        (None, Some(creator)) => format!("Threads by @{creator}"),
        (None, None) => format!("Threads {code}"),
    }
}

/// The post as something to download: its one picture or video, or a gallery
/// of them in the order the post shows them.
fn read(node: &Value, requested_url: &str) -> AppResult<MediaMetadata> {
    let code = text(node, "/code").unwrap_or_default();
    let creator = text(node, "/user/username");
    let caption = text(node, "/caption/text");
    let canonical_url = match &creator {
        Some(creator) => format!("https://www.threads.com/@{creator}/post/{code}"),
        None => text(node, "/permalink").unwrap_or_else(|| format!("https://www.threads.com/t/{code}")),
    };
    let post = Post {
        url: requested_url.to_string(),
        canonical_url,
        title: title_from(caption.as_deref(), creator.as_deref(), &code),
        creator,
        description: caption,
        upload_date: node
            .get("taken_at")
            .and_then(Value::as_i64)
            .and_then(|at| chrono::DateTime::from_timestamp(at, 0))
            .map(|at| at.format("%Y%m%d").to_string()),
        like_count: number(node, "like_count"),
        has_audio: node.get("has_audio").and_then(Value::as_bool) != Some(false),
    };

    let carousel = node.get("carousel_media").and_then(Value::as_array).filter(|media| !media.is_empty());
    let items: Vec<MediaMetadata> = match carousel {
        Some(media) => media.iter().filter_map(|child| item(&post, child)).collect(),
        None => item(&post, node).into_iter().collect(),
    };
    // One item of a carousel, as a list of an account's posts names it.
    if let Some(position) = picked_item(requested_url).filter(|position| (1..=items.len()).contains(position)) {
        if items.len() > 1 {
            let mut one = items.into_iter().nth(position - 1).expect("checked above");
            one.title = format!("{} ({position})", post.title);
            one.canonical_url = format!("{}?img_index={position}", post.canonical_url);
            return Ok(one);
        }
    }
    super::gallery(Some(post.title.clone()), Some(post.canonical_url.clone()), items)
        .ok_or_else(|| AppError::Unsupported("there is nothing to download in this post: it has no photo or video".into()))
}

/// The carousel item a link names, 1-based, as Threads' and Instagram's own
/// `img_index` does.
fn picked_item(url: &str) -> Option<usize> {
    let parsed = reqwest::Url::parse(url).ok()?;
    let value = parsed.query_pairs().find(|(key, _)| key == "img_index")?.1;
    value.parse().ok()
}

/// One picture or video of the post.
fn item(post: &Post, node: &Value) -> Option<MediaMetadata> {
    let picture = best_picture(node);
    let videos = node.get("video_versions").and_then(Value::as_array).filter(|versions| !versions.is_empty());
    let (kind, formats, duration) = match videos {
        Some(versions) => {
            let has_audio = post.has_audio && node.get("has_audio").and_then(Value::as_bool) != Some(false);
            let mut formats = progressive(versions, has_audio);
            let manifest = node.get("video_dash_manifest").and_then(Value::as_str).unwrap_or_default();
            formats.extend(dash(manifest, has_audio));
            let duration = node
                .get("video_duration")
                .and_then(Value::as_f64)
                .or_else(|| manifest_duration(manifest))
                .filter(|seconds| *seconds > 0.0);
            (MediaKind::Video, formats, duration)
        }
        None => {
            let (url, width, height) = picture.clone()?;
            (MediaKind::Image, vec![super::image_format("image", url, width, height, Vec::new())], None)
        }
    };
    if formats.is_empty() {
        return None;
    }
    Some(MediaMetadata {
        media_kind: kind,
        thumbnail_url: picture.map(|(url, _, _)| url),
        duration_sec: duration,
        formats,
        ..blank(post)
    })
}

fn blank(post: &Post) -> MediaMetadata {
    MediaMetadata {
        url: post.url.clone(),
        canonical_url: post.canonical_url.clone(),
        platform: PlatformId::Threads,
        platform_label: PlatformId::Threads.label().to_string(),
        provider_id: PROVIDER_ID.to_string(),
        media_kind: MediaKind::Video,
        title: post.title.clone(),
        creator: post.creator.clone(),
        description: post.description.clone(),
        thumbnail_url: None,
        duration_sec: None,
        view_count: None,
        like_count: post.like_count,
        upload_date: post.upload_date.clone(),
        is_live: false,
        formats: Vec::new(),
        entry_count: None,
        watermark_support: WatermarkSupport::NotApplicable,
        range_fetchable: false,
        warnings: Vec::new(),
        entries: Vec::new(),
        tracks: Vec::new(),
        items: Vec::new(),
        music: None,
        listing: false,
        list_url: None,
        subtitles: Vec::new(),
        file_tags: Default::default(),
    }
}

fn best_picture(node: &Value) -> Option<(String, Option<u32>, Option<u32>)> {
    let size = |candidate: &Value, key: &str| candidate.get(key).and_then(Value::as_u64).map(|n| n as u32);
    node.pointer("/image_versions2/candidates")
        .and_then(Value::as_array)?
        .iter()
        .filter_map(|candidate| {
            let url = candidate.get("url").and_then(Value::as_str).filter(|url| url.starts_with("http"))?;
            Some((url.to_string(), size(candidate, "width"), size(candidate, "height")))
        })
        .max_by_key(|(_, width, height)| u64::from(width.unwrap_or(0)) * u64::from(height.unwrap_or(0)))
}

fn video_format(id: String, kind: FormatKind, url: String) -> MediaFormat {
    MediaFormat {
        id,
        kind,
        container: "mp4".to_string(),
        protocol: "https".to_string(),
        has_video: kind != FormatKind::Audio,
        has_audio: kind != FormatKind::Video,
        width: None,
        height: None,
        fps: None,
        vcodec: None,
        acodec: None,
        tbr: None,
        vbr: None,
        abr: None,
        filesize: None,
        filesize_approx: None,
        quality_label: "Original".to_string(),
        watermarked: None,
        note: None,
        needs_engine_download: false,
        language: None,
        language_preference: None,
        url: Some(url),
        http_headers: Vec::new(),
    }
}

/// The video's ready-made files, picture and sound together. Usually the same
/// file under several entries, so each address is offered once.
fn progressive(versions: &[Value], has_audio: bool) -> Vec<MediaFormat> {
    let mut seen = std::collections::HashSet::new();
    versions
        .iter()
        .filter_map(|version| {
            let url = version.get("url").and_then(Value::as_str).filter(|url| url.starts_with("http"))?;
            if !seen.insert(url.to_string()) {
                return None;
            }
            let width = version.get("width").and_then(Value::as_u64).map(|n| n as u32);
            let height = version.get("height").and_then(Value::as_u64).map(|n| n as u32);
            let mut format = video_format(format!("mp4-{}", seen.len()), FormatKind::Muxed, url.to_string());
            format.has_audio = has_audio;
            format.width = width;
            format.height = height;
            format.vcodec = Some("avc1".to_string());
            format.acodec = has_audio.then(|| "aac".to_string());
            format.quality_label = quality_label(width, height);
            Some(format)
        })
        .collect()
}

fn quality_label(width: Option<u32>, height: Option<u32>) -> String {
    match width.zip(height) {
        Some((width, height)) if width > 0 && height > 0 => format!("{}p", width.min(height)),
        _ => "Original".to_string(),
    }
}

/// The renditions of the video's DASH manifest, as separate picture and sound
/// files: the sharpest picture Threads publishes is only there. A picture is
/// offered only with a sound to put beside it, unless the video has none.
fn dash(manifest: &str, has_audio: bool) -> Vec<MediaFormat> {
    static REPRESENTATION: once_cell::sync::Lazy<Regex> = once_cell::sync::Lazy::new(|| {
        Regex::new(r"(?s)<Representation\b([^>]*)>(.*?)</Representation>").expect("valid pattern")
    });
    static BASE_URL: once_cell::sync::Lazy<Regex> =
        once_cell::sync::Lazy::new(|| Regex::new(r"<BaseURL>([^<]+)</BaseURL>").expect("valid pattern"));

    let mut pictures = Vec::new();
    let mut sounds = Vec::new();
    for found in REPRESENTATION.captures_iter(manifest) {
        let attributes = &found[1];
        let Some(url) = BASE_URL.captures(&found[2]).map(|base| unescape(base[1].trim())) else {
            continue;
        };
        if !url.starts_with("http") {
            continue;
        }
        let id = attribute(attributes, "id").unwrap_or_default();
        let mime = attribute(attributes, "mimeType").unwrap_or_default();
        let codecs = attribute(attributes, "codecs");
        let kbps = attribute(attributes, "bandwidth").and_then(|bits| bits.parse::<f64>().ok()).map(|bits| bits / 1000.0);
        let size = attribute(attributes, "FBContentLength").and_then(|bytes| bytes.parse::<u64>().ok());
        if mime.starts_with("video/") {
            let width = attribute(attributes, "width").and_then(|n| n.parse().ok());
            let height = attribute(attributes, "height").and_then(|n| n.parse().ok());
            let mut format = video_format(format!("dash-{id}"), FormatKind::Video, url);
            format.width = width;
            format.height = height;
            format.fps = attribute(attributes, "frameRate").and_then(|rate| frame_rate(&rate));
            format.vcodec = codecs;
            format.tbr = kbps;
            format.vbr = kbps;
            format.filesize = size;
            format.quality_label = quality_label(width, height);
            pictures.push(format);
        } else if mime.starts_with("audio/") {
            let mut format = video_format(format!("dash-{id}"), FormatKind::Audio, url);
            format.container = "m4a".to_string();
            format.acodec = codecs;
            format.tbr = kbps;
            format.abr = kbps;
            format.filesize = size;
            format.quality_label = kbps.map_or_else(|| "Audio".to_string(), |kbps| format!("{} kbps", kbps.round()));
            sounds.push(format);
        }
    }
    if has_audio && sounds.is_empty() {
        return Vec::new();
    }
    pictures.extend(sounds);
    pictures
}

fn attribute(attributes: &str, name: &str) -> Option<String> {
    let start = attributes.find(&format!(" {name}=\""))? + name.len() + 3;
    let end = attributes[start..].find('"')? + start;
    Some(unescape(&attributes[start..end]))
}

fn unescape(text: &str) -> String {
    text.replace("&amp;", "&").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&apos;", "'")
}

/// `30`, or `15360/512`.
fn frame_rate(rate: &str) -> Option<f64> {
    let value = match rate.split_once('/') {
        Some((top, bottom)) => top.parse::<f64>().ok()? / bottom.parse::<f64>().ok().filter(|n| *n > 0.0)?,
        None => rate.parse().ok()?,
    };
    (value > 0.0).then_some(value)
}

/// The length a manifest gives, `PT1M2.5S` and the like.
fn manifest_duration(manifest: &str) -> Option<f64> {
    let start = manifest.find("mediaPresentationDuration=\"PT")? + "mediaPresentationDuration=\"PT".len();
    let end = manifest[start..].find('"')? + start;
    let mut seconds = 0.0;
    let mut number = String::new();
    for c in manifest[start..end].chars() {
        match c {
            'H' => seconds += number.parse::<f64>().ok()? * 3600.0,
            'M' => seconds += number.parse::<f64>().ok()? * 60.0,
            'S' => seconds += number.parse::<f64>().ok()?,
            _ => {
                number.push(c);
                continue;
            }
        }
        number.clear();
    }
    (seconds > 0.0).then_some(seconds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn addresses_are_told_apart() {
        let post = |code: &str| Some(Address::Post(code.to_string()));
        assert_eq!(address("https://www.threads.com/@zuck/post/CuXF3-5p-sP"), post("CuXF3-5p-sP"));
        assert_eq!(address("https://threads.net/@zuck/post/CuXF3-5p-sP/media?x=1"), post("CuXF3-5p-sP"));
        assert_eq!(address("https://www.threads.com/t/CuXF3-5p-sP"), post("CuXF3-5p-sP"));
        assert_eq!(address("https://www.threads.com/share/_jwT8A4w2"), Some(Address::Share));
        assert_eq!(address("https://www.threads.com/@Gezgin.Ada"), Some(Address::Profile("gezgin.ada".into())));
        assert_eq!(address("https://www.threads.com/@gezgin.ada/media"), Some(Address::Profile("gezgin.ada".into())));
        for page in [
            "https://www.threads.com/",
            "https://www.threads.com/login/",
            "https://www.threads.com/search?q=a",
            "https://www.threads.com/@gezgin.ada/activity",
            "https://www.threads.com/@bad-name",
        ] {
            assert_eq!(address(page), Some(Address::Page), "{page}");
        }
        for elsewhere in ["https://www.instagram.com/p/x/", "https://threads.com.example.test/t/x", "ftp://threads.com/t/x"] {
            assert_eq!(address(elsewhere), None, "{elsewhere}");
        }
    }

    #[test]
    fn a_request_goes_to_threads_com() {
        assert_eq!(
            request_url("http://threads.net/@a/post/B1?xmt=1#c").as_deref(),
            Some("https://www.threads.com/@a/post/B1")
        );
        assert_eq!(
            request_url("https://www.threads.com/share/_jwT8A4w2?x=1").as_deref(),
            Some("https://www.threads.com/share/_jwT8A4w2?x=1")
        );
    }

    #[test]
    fn the_login_page_is_recognised() {
        let url = |text: &str| reqwest::Url::parse(text).unwrap();
        assert!(is_login(&url("https://www.threads.com/login/")));
        assert!(is_login(&url("https://www.threads.com/accounts/login/?next=/a")));
        assert!(!is_login(&url("https://www.threads.com/@a/post/B1")));
    }

    fn page(blocks: &[Value]) -> String {
        let scripts: String = blocks
            .iter()
            .map(|block| format!(r#"<script type="application/json" data-content-len="9" data-sjs>{block}</script>"#))
            .collect();
        format!(r#"<html><head><script>var a = 1;</script></head><body>{scripts}</body></html>"#)
    }

    fn manifest() -> String {
        concat!(
            r#"<?xml version="1.0"?><MPD mediaPresentationDuration="PT1M2.5S"><Period><AdaptationSet>"#,
            r#"<Representation id="1v" bandwidth="331501" codecs="vp09.00.30.08" mimeType="video/mp4" FBContentLength="388133" width="960" height="540" frameRate="15360/512"><BaseURL>https://cdn.test/540.mp4?a=1&amp;b=2</BaseURL></Representation>"#,
            r#"<Representation id="2v" bandwidth="1475291" codecs="vp09.00.40.08" mimeType="video/mp4" width="1920" height="1080"><BaseURL>https://cdn.test/1080.mp4</BaseURL></Representation>"#,
            r#"</AdaptationSet><AdaptationSet><Representation id="3a" bandwidth="64000" codecs="mp4a.40.5" mimeType="audio/mp4"><BaseURL>https://cdn.test/a.m4a</BaseURL></Representation>"#,
            r#"</AdaptationSet></Period></MPD>"#
        )
        .to_string()
    }

    fn video_post() -> Value {
        json!({
            "code": "V1", "pk": "1", "media_type": 2, "has_audio": true, "taken_at": 1_763_000_000, "like_count": 1216,
            "user": { "username": "gezgin.ada" },
            "caption": { "text": "\n Kapadokya'da bir sabah \n#gezi" },
            "image_versions2": { "candidates": [
                { "url": "https://cdn.test/small.jpg", "width": 640, "height": 360 },
                { "url": "https://cdn.test/big.jpg", "width": 1920, "height": 1080 }
            ] },
            "video_versions": [
                { "type": 101, "url": "https://cdn.test/720.mp4", "width": 1280, "height": 720 },
                { "type": 102, "url": "https://cdn.test/720.mp4", "width": 1280, "height": 720 }
            ],
            "video_dash_manifest": manifest(),
            "text_post_app_info": { "direct_replies": { "edges": [ { "node": { "posts": { "edges": [ { "node": {
                "code": "R1", "media_type": 1,
                "image_versions2": { "candidates": [{ "url": "https://cdn.test/reply.jpg", "width": 10, "height": 10 }] }
            } } ] } } } ] } }
        })
    }

    #[test]
    fn the_post_is_found_among_its_replies() {
        let html = page(&[json!({ "other": true }), json!({ "require": [[{ "data": { "media": video_post() } }]] })]);
        assert_eq!(find_post(&html, "V1").and_then(|post| post["pk"].as_str().map(str::to_string)).as_deref(), Some("1"));
        assert_eq!(find_post(&html, "R1").and_then(|post| post["media_type"].as_u64()), Some(1));
        assert!(find_post(&html, "NOPE").is_none());
    }

    #[test]
    fn a_video_offers_its_file_and_its_sharper_renditions() {
        let post = read(&video_post(), "https://www.threads.com/share/x").unwrap();
        assert_eq!(post.media_kind, MediaKind::Video);
        assert_eq!(post.title, "Kapadokya'da bir sabah");
        assert_eq!(post.canonical_url, "https://www.threads.com/@gezgin.ada/post/V1");
        assert_eq!(post.url, "https://www.threads.com/share/x");
        assert_eq!(post.creator.as_deref(), Some("gezgin.ada"));
        assert_eq!(post.upload_date.as_deref(), Some("20251113"));
        assert_eq!(post.like_count, Some(1216));
        assert_eq!(post.thumbnail_url.as_deref(), Some("https://cdn.test/big.jpg"));
        assert_eq!(post.duration_sec, Some(62.5));

        let kinds: Vec<(FormatKind, &str)> =
            post.formats.iter().map(|format| (format.kind, format.url.as_deref().unwrap())).collect();
        assert_eq!(
            kinds,
            [
                (FormatKind::Muxed, "https://cdn.test/720.mp4"),
                (FormatKind::Video, "https://cdn.test/540.mp4?a=1&b=2"),
                (FormatKind::Video, "https://cdn.test/1080.mp4"),
                (FormatKind::Audio, "https://cdn.test/a.m4a"),
            ]
        );
        let sharp = &post.formats[2];
        assert_eq!((sharp.height, sharp.quality_label.as_str(), sharp.has_audio), (Some(1080), "1080p", false));
        assert_eq!(post.formats[1].fps, Some(30.0));
        assert_eq!(post.formats[1].filesize, Some(388_133));
        assert_eq!(post.formats[3].container, "m4a");
    }

    #[test]
    fn a_picture_with_no_sound_beside_it_is_not_offered() {
        let without_sound = manifest().replace("audio/mp4", "text/plain");
        assert!(dash(&without_sound, true).is_empty());
        assert_eq!(dash(&without_sound, false).len(), 2, "a silent video needs no sound");
    }

    #[test]
    fn a_carousel_is_a_gallery_in_its_order() {
        let node = json!({
            "code": "C1", "media_type": 8, "user": { "username": "a" },
            "carousel_media": [
                { "media_type": 1, "image_versions2": { "candidates": [{ "url": "https://cdn.test/1.jpg", "width": 1080, "height": 1350 }] } },
                { "media_type": 2,
                  "image_versions2": { "candidates": [{ "url": "https://cdn.test/2.jpg", "width": 720, "height": 1280 }] },
                  "video_versions": [{ "url": "https://cdn.test/2.mp4", "width": 720, "height": 1280 }] }
            ]
        });
        let post = read(&node, "https://www.threads.com/@a/post/C1").unwrap();
        assert_eq!(post.media_kind, MediaKind::Gallery);
        assert_eq!(post.title, "Threads by @a");
        assert_eq!(post.entry_count, Some(2));
        let kinds: Vec<MediaKind> = post.items.iter().map(|item| item.kind).collect();
        assert_eq!(kinds, [MediaKind::Image, MediaKind::Video]);
        assert_eq!(post.entries[0].formats[0].quality_label, "1080x1350");
        assert_eq!(post.entries[1].formats[0].quality_label, "720p");
    }

    #[test]
    fn a_post_of_words_alone_has_nothing_to_download() {
        let node = json!({ "code": "T1", "media_type": 19, "caption": { "text": "merhaba" }, "image_versions2": { "candidates": [] } });
        assert!(matches!(read(&node, "https://www.threads.com/t/T1"), Err(AppError::Unsupported(_))));
    }

    #[test]
    fn a_long_caption_is_cut_to_a_title() {
        let title = title_from(Some(&"ş".repeat(100)), None, "X");
        assert_eq!(title.chars().count(), 80);
        assert!(title.ends_with("..."));
        assert_eq!(title_from(None, None, "X"), "Threads X");
    }

    fn carousel(code: &str) -> Value {
        json!({
            "code": code, "media_type": 8, "user": { "username": "a", "full_name": "Ayşe", "profile_pic_url": "https://cdn.test/me.jpg" },
            "caption": { "text": "iki kare" },
            "carousel_media": [
                { "media_type": 1, "image_versions2": { "candidates": [{ "url": "https://cdn.test/1.jpg", "width": 10, "height": 10 }] } },
                { "media_type": 2, "video_versions": [{ "url": "https://cdn.test/2.mp4", "width": 720, "height": 1280 }],
                  "image_versions2": { "candidates": [{ "url": "https://cdn.test/2.jpg", "width": 10, "height": 10 }] } }
            ]
        })
    }

    #[test]
    fn a_carousel_item_is_named_by_its_index() {
        let one = read(&carousel("C1"), "https://www.threads.com/@a/post/C1?img_index=2").unwrap();
        assert_eq!(one.media_kind, MediaKind::Video);
        assert_eq!(one.title, "iki kare (2)");
        assert_eq!(one.canonical_url, "https://www.threads.com/@a/post/C1?img_index=2");
        assert_eq!(one.formats[0].url.as_deref(), Some("https://cdn.test/2.mp4"));
        // Out of range, or no index: the whole post.
        assert_eq!(read(&carousel("C1"), "https://www.threads.com/@a/post/C1?img_index=9").unwrap().entry_count, Some(2));
        assert_eq!(picked_item("https://www.threads.com/@a/post/C1"), None);
    }

    fn graphql_page(codes: &[&str], cursor: Option<&str>) -> Value {
        let edges: Vec<Value> = codes
            .iter()
            .map(|code| json!({ "node": { "thread_items": [{ "post": video_post_with(code) }] } }))
            .collect();
        json!({ "data": { "mediaData": {
            "edges": edges,
            "page_info": { "end_cursor": cursor, "has_next_page": cursor.is_some() }
        } } })
    }

    fn video_post_with(code: &str) -> Value {
        let mut post = video_post();
        post["code"] = json!(code);
        post
    }

    #[test]
    fn an_accounts_page_gives_its_posts_its_cursor_and_its_query() {
        let mut html = page(&[graphql_page(&["V1", "V2"], Some("CUR1"))]);
        html.push_str(r#"<script>{"queryID":"2933","variables":{"first":4,"userID":"42","__relay_internal__pv__X":true},"x":1,"queryName":"BarcelonaProfileMediaTabDirectQuery"}</script>"#);
        html.push_str(r#"<script>["DTSGInitialData",[],{"token":"DT:1"}]["LSD",[],{"token":"L1"}]</script>"#);
        let first = posts_in_page(&html);
        assert_eq!(first.posts.len(), 2);
        assert_eq!(first.cursor.as_deref(), Some("CUR1"));
        assert!(first.more);
        let query = next_page_query(&html).unwrap();
        assert_eq!(query.doc_id, "2933");
        assert_eq!(query.variables["userID"], "42");
        assert_eq!((query.dtsg.as_str(), query.lsd.as_str()), ("DT:1", "L1"));
        assert!(next_page_query("<html></html>").is_none());

        let last = posts_in(&graphql_page(&["V3"], None)).unwrap();
        assert!(!last.more && last.cursor.is_none());
    }

    #[test]
    fn an_accounts_posts_are_rows_and_a_carousel_a_row_per_item() {
        let posts = vec![video_post(), carousel("C1"), video_post(), json!({ "code": "T1", "media_type": 19 })];
        let rows = listed_entries(&posts);
        let addresses: Vec<&str> = rows.iter().map(|row| row.canonical_url.as_str()).collect();
        assert_eq!(
            addresses,
            [
                "https://www.threads.com/@gezgin.ada/post/V1",
                "https://www.threads.com/@a/post/C1?img_index=1",
                "https://www.threads.com/@a/post/C1?img_index=2",
            ],
            "the repeat and the post of words alone are left out"
        );
        assert!(rows.iter().all(|row| row.formats.is_empty() && row.url == row.canonical_url));
        assert_eq!(rows[2].media_kind, MediaKind::Video);

        let list = listing("a", posts.get(1), rows, vec![WARN_PARTIAL.into()], "https://threads.net/@A");
        assert!(list.listing);
        assert_eq!(list.title, "Ayşe (@a)");
        assert_eq!(list.canonical_url, "https://www.threads.com/@a");
        assert_eq!(list.url, "https://threads.net/@A");
        assert_eq!(list.thumbnail_url.as_deref(), Some("https://cdn.test/me.jpg"));
        assert_eq!(list.entry_count, Some(3));
        assert_eq!(list.tracks[1].url.as_deref(), Some("https://www.threads.com/@a/post/C1?img_index=1"));
        assert_eq!(list.warnings, [WARN_PARTIAL]);
    }

    #[test]
    fn a_form_and_a_cookie_are_written_and_read() {
        assert_eq!(form(&[("a", "b c"), ("v", "{\"x\":1}")]), "a=b%20c&v=%7B%22x%22%3A1%7D");
        assert_eq!(cookie_value("sessionid=s; csrftoken=abc; ds_user_id=1", "csrftoken"), Some("abc"));
        assert_eq!(cookie_value("xcsrftoken=no", "csrftoken"), None);
    }

    #[tokio::test]
    async fn only_threads_addresses_wait_their_turn() {
        assert!(pace_download("https://www.youtube.com/watch?v=x", || true).await.is_ok());
        assert!(matches!(pace_download("https://www.threads.com/t/x", || true).await, Err(AppError::Canceled)));
    }

    #[test]
    fn manifest_lengths_and_rates_are_read() {
        assert_eq!(manifest_duration(r#"<MPD mediaPresentationDuration="PT9.366667S">"#), Some(9.366667));
        assert_eq!(manifest_duration(r#"<MPD mediaPresentationDuration="PT1H0M1S">"#), Some(3601.0));
        assert_eq!(manifest_duration("<MPD>"), None);
        assert_eq!(frame_rate("30"), Some(30.0));
        assert_eq!(frame_rate("1/0"), None);
    }
}
