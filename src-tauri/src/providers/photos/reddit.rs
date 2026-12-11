//! Photos, galleries, share links, and fallback video metadata on Reddit.
//!
//! Reddit serves post JSON at `/comments/<id>/.json?raw_json=1`. Image posts
//! and galleries are read directly here; video and external link posts hand
//! their resolved target URL to the engine with a direct `reddit_video`
//! fallback when the engine is blocked.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use once_cell::sync::Lazy;
use regex::Regex;
use reqwest::header::{ACCEPT, COOKIE, USER_AGENT};
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::model::{
    FormatKind, MediaFormat, MediaKind, MediaMetadata, PlatformId, WatermarkSupport,
};
use crate::providers::{detect, image_format};
use crate::settings::Settings;

use super::{cookie_header, response_cookies, upload_date, Post, Reading, PROVIDER_ID};

/// The anonymous session lasts far longer than this; renewing it now and then
/// costs one request and keeps a stale one from failing every read.
const SESSION_TTL: Duration = Duration::from_secs(6 * 60 * 60);
const PAGE_ACCEPT: &str = "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8";
// Reddit's WAF frequently returns 403 to non-browser TLS stacks wearing a browser UA.
const REDDIT_CLIENT_UA: &str = concat!("android:app.umdplus:v", env!("CARGO_PKG_VERSION"));

static HTML_POST_ID: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?:https?://(?:www\.|old\.|m\.)?reddit\.com)?/(?:r/[^/"'?#\s]+/)?comments/([A-Za-z0-9]{4,12})(?:[/?"'#\s]|$)"#,
    )
    .expect("reddit post id pattern is valid")
});

struct Session {
    cookies: String,
    /// The network settings it was made under.
    signature: String,
    at: Instant,
}

static SESSION: Lazy<Mutex<Option<Session>>> = Lazy::new(|| Mutex::new(None));

pub async fn analyze(url: &str, settings: &Settings) -> AppResult<Reading> {
    let Some(address) = post_address(url) else {
        return Ok(Reading::Elsewhere);
    };
    let client = crate::net::client(settings)?;

    let (id, was_share) = match address {
        PostAddress::Id(id) => (id, false),
        PostAddress::Share => match resolve_share_id(url, settings, &client).await {
            Some(id) => (id, true),
            None => return Ok(Reading::Elsewhere),
        },
    };

    let listing = match fetch_listing(&client, &id, settings).await {
        Ok(listing) => listing,
        Err(err) => {
            if was_share {
                return Ok(Reading::Redirect {
                    url: format!("https://www.reddit.com/comments/{id}/"),
                    fallback: None,
                });
            }
            return Err(err);
        }
    };

    if let Some(photos) = parse_listing(&listing, url) {
        return Ok(Reading::Photos(Box::new(photos)));
    }

    let canonical = canonical_comments_url(&listing, &id);
    if let Some(video_fallback) = resolve_video(&listing, url, &client).await {
        return Ok(Reading::Redirect {
            url: canonical,
            fallback: Some(Box::new(video_fallback)),
        });
    }

    if let Some(external) = external_media_url(&listing) {
        return Ok(Reading::Redirect {
            url: external,
            fallback: None,
        });
    }

    if was_share {
        return Ok(Reading::Redirect {
            url: canonical,
            fallback: None,
        });
    }
    Ok(Reading::Elsewhere)
}

enum PostAddress {
    Id(String),
    Share,
}

/// The post a Reddit address points at, when it points at one.
fn post_address(url: &str) -> Option<PostAddress> {
    if let Some(direct) = direct_post_address(url) {
        return Some(direct);
    }

    // Reddit redirects adult share links to `/over18?dest=<canonical>` before cookies take effect.
    let parsed = parse_http_url(url)?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    if !(host == "reddit.com" || host.ends_with(".reddit.com")) {
        return None;
    }
    if parsed.path().trim_end_matches('/') == "/over18" {
        let dest = parsed.query_pairs().find(|(k, _)| k == "dest")?.1;
        return direct_post_address(&dest);
    }
    None
}

fn direct_post_address(url: &str) -> Option<PostAddress> {
    let info = detect::classify(url)?;
    let path = info.path.split(['?', '#']).next().unwrap_or_default();
    let segments: Vec<&str> = path.split('/').filter(|segment| !segment.is_empty()).collect();

    // redd.it/<id>
    if info.host == "redd.it" {
        return segments
            .first()
            .filter(|id| is_post_id(id))
            .map(|id| PostAddress::Id(id.to_string()));
    }
    if !(info.host == "reddit.com" || info.host.ends_with(".reddit.com")) {
        return None;
    }

    // .../comments/<id>/... and /gallery/<id>
    if let Some(marker) = segments
        .iter()
        .position(|segment| *segment == "comments" || *segment == "gallery")
    {
        return segments
            .get(marker + 1)
            .filter(|id| is_post_id(id))
            .map(|id| PostAddress::Id(id.to_string()));
    }
    // /r/<subreddit>/s/<code> and /u/<user>/s/<code>, what the apps' Share button produces.
    if segments.len() >= 4 && matches!(segments[0], "r" | "u" | "user") && segments[2] == "s" {
        return Some(PostAddress::Share);
    }
    None
}

fn parse_http_url(raw: &str) -> Option<reqwest::Url> {
    let trimmed = raw.trim();
    if trimmed.contains("://") {
        reqwest::Url::parse(trimmed).ok()
    } else {
        reqwest::Url::parse(&format!("https://{trimmed}")).ok()
    }
}

fn share_candidates(url: &str) -> Vec<(String, bool)> {
    let Some(parsed) = parse_http_url(url) else {
        return vec![(url.to_string(), false)];
    };
    let mut path_and_query = parsed.path().to_string();
    if let Some(query) = parsed.query() {
        path_and_query.push('?');
        path_and_query.push_str(query);
    }
    vec![
        (format!("https://www.reddit.com{path_and_query}"), false),
        (format!("https://old.reddit.com{path_and_query}"), true),
        (format!("https://www.reddit.com{path_and_query}"), true),
    ]
}

fn post_id_in_html(body: &str) -> Option<String> {
    HTML_POST_ID
        .captures(body)
        .and_then(|caps| caps.get(1))
        .map(|m| m.as_str())
        .filter(|id| is_post_id(id))
        .map(str::to_string)
}

async fn resolve_share_id(
    url: &str,
    settings: &Settings,
    client: &reqwest::Client,
) -> Option<String> {
    for (candidate, use_client_ua) in share_candidates(url) {
        let cookie = match crate::bridge::site_cookie_header(settings, crate::bridge::Site::Reddit, &candidate) {
            Some(account) => format!("{account}; over18=1"),
            None => "over18=1".to_string(),
        };
        let mut request = client
            .get(&candidate)
            .header(ACCEPT, PAGE_ACCEPT)
            .header(COOKIE, cookie);
        if use_client_ua && settings.custom_user_agent.is_none() {
            request = request.header(USER_AGENT, REDDIT_CLIENT_UA);
        }
        let Ok(response) = request.send().await else {
            continue;
        };
        if let Some(PostAddress::Id(id)) = post_address(response.url().as_str()) {
            return Some(id);
        }
        if let Ok(body) = response.text().await {
            if let Some(id) = post_id_in_html(&body) {
                return Some(id);
            }
        }
    }
    None
}

async fn try_fetch_listing(
    client: &reqwest::Client,
    address: &str,
    cookie: &str,
    use_client_ua: bool,
    settings: &Settings,
) -> AppResult<(u16, Option<Value>)> {
    let mut request = client
        .get(address)
        .header(ACCEPT, "application/json")
        .header(COOKIE, cookie);
    if use_client_ua && settings.custom_user_agent.is_none() {
        request = request.header(USER_AGENT, REDDIT_CLIENT_UA);
    }
    let response = request.send().await?;
    let status = response.status().as_u16();
    if !response.status().is_success() {
        return Ok((status, None));
    }
    let body = response.text().await?;
    Ok((status, serde_json::from_str::<Value>(&body).ok()))
}

async fn fetch_listing(
    client: &reqwest::Client,
    id: &str,
    settings: &Settings,
) -> AppResult<Value> {
    let www = format!("https://www.reddit.com/comments/{id}/.json?raw_json=1");
    let old = format!("https://old.reddit.com/comments/{id}/.json?raw_json=1");

    // Reddit answers a signed-out reader 403 for most posts now, and an
    // adult one always: the account the browser lends is asked with first.
    for (address, use_client_ua) in [(&www, false), (&old, true), (&www, true)] {
        if let Some(account) =
            crate::bridge::site_cookie_header(settings, crate::bridge::Site::Reddit, address)
        {
            let cookie = format!("{account}; over18=1");
            if let Ok((_, Some(listing))) =
                try_fetch_listing(client, address, &cookie, use_client_ua, settings).await
            {
                return Ok(listing);
            }
        }
    }

    let mut fresh = false;
    loop {
        let cookies = session(client, settings, fresh).await?;
        let cookie = format!("{cookies}; over18=1");
        let mut last_status = 403;
        for (address, use_client_ua) in [(&www, false), (&old, true)] {
            let (status, parsed) =
                try_fetch_listing(client, address, &cookie, use_client_ua, settings).await?;
            if let Some(listing) = parsed {
                return Ok(listing);
            }
            last_status = status;
        }
        if last_status == 403 && !fresh {
            fresh = true;
            continue;
        }
        return Err(AppError::from_status(
            last_status,
            "the post could not be read",
        ));
    }
}

fn is_post_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 12 && id.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

async fn session(client: &reqwest::Client, settings: &Settings, renew: bool) -> AppResult<String> {
    let signature = format!("{:?}|{:?}", settings.proxy_url, settings.custom_user_agent);
    if !renew {
        let guard = SESSION.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(session) = guard.as_ref() {
            if session.signature == signature && session.at.elapsed() < SESSION_TTL {
                return Ok(session.cookies.clone());
            }
        }
    }

    let mut request = client.get("https://old.reddit.com/");
    if settings.custom_user_agent.is_none() {
        request = request.header(USER_AGENT, REDDIT_CLIENT_UA);
    }
    let response = request.send().await?;
    let status = response.status();
    let cookies = cookie_header(&response_cookies(response.headers()));
    if !status.is_success() || cookies.is_empty() {
        return Err(AppError::from_status(
            if status.is_success() { 403 } else { status.as_u16() },
            "Reddit did not start a session",
        ));
    }

    *SESSION.lock().unwrap_or_else(|e| e.into_inner()) = Some(Session {
        cookies: cookies.clone(),
        signature,
        at: Instant::now(),
    });
    Ok(cookies)
}

fn post_nodes(listing: &Value) -> Option<(&Value, &Value)> {
    let data = listing.get(0)?.pointer("/data/children/0/data")?;
    // A crosspost carries its media on the post it shares.
    let source = data
        .pointer("/crosspost_parent_list/0")
        .filter(|parent| {
            parent.get("is_gallery").is_some()
                || parent.get("post_hint").is_some()
                || parent.get("is_video").and_then(Value::as_bool) == Some(true)
                || parent.pointer("/secure_media/reddit_video").is_some()
                || parent.pointer("/media/reddit_video").is_some()
        })
        .unwrap_or(data);
    Some((data, source))
}

fn post_info(data: &Value, requested_url: &str) -> Post {
    let text = |node: &Value, key: &str| node.get(key).and_then(Value::as_str).map(str::to_string);
    Post {
        platform: PlatformId::Reddit,
        url: requested_url.to_string(),
        canonical_url: text(data, "permalink")
            .map(|link| format!("https://www.reddit.com{link}"))
            .unwrap_or_else(|| requested_url.to_string()),
        title: text(data, "title")
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| "Reddit post".into()),
        creator: text(data, "author").filter(|author| author != "[deleted]"),
        description: text(data, "selftext").filter(|body| !body.trim().is_empty()),
        upload_date: data
            .get("created_utc")
            .and_then(Value::as_f64)
            .and_then(|time| upload_date(time as i64)),
        view_count: None,
        like_count: data.get("ups").and_then(Value::as_u64),
    }
}

fn canonical_comments_url(listing: &Value, id: &str) -> String {
    listing
        .get(0)
        .and_then(|node| node.pointer("/data/children/0/data/permalink"))
        .and_then(Value::as_str)
        .filter(|link| link.starts_with('/'))
        .map(|link| format!("https://www.reddit.com{link}"))
        .unwrap_or_else(|| format!("https://www.reddit.com/comments/{id}/"))
}

/// The post as photos, or `None` when it is not an image post or a gallery.
fn parse_listing(listing: &Value, requested_url: &str) -> Option<MediaMetadata> {
    let (data, source) = post_nodes(listing)?;
    let post = post_info(data, requested_url);

    if source.get("is_gallery").and_then(Value::as_bool) == Some(true) {
        let metadata = source.get("media_metadata")?;
        let items: Vec<MediaMetadata> = source
            .pointer("/gallery_data/items")
            .and_then(Value::as_array)?
            .iter()
            .filter_map(|item| {
                let media_id = item.get("media_id").and_then(Value::as_str)?;
                let media = metadata.get(media_id)?;
                gallery_item(&post, media_id, media)
            })
            .collect();
        return post.assemble(items);
    }

    let address = source
        .get("url_overridden_by_dest")
        .or_else(|| source.get("url"))
        .and_then(Value::as_str)?;
    let is_image = source.get("post_hint").and_then(Value::as_str) == Some("image")
        || detect::classify(address)
            .and_then(|info| info.direct_extension)
            .is_some_and(|extension| detect::is_image_extension(&extension));
    if !is_image {
        return None;
    }

    let preview = source.pointer("/preview/images/0");
    let source_size = |key: &str| {
        preview
            .and_then(|image| image.pointer(&format!("/source/{key}")))
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
    };
    let photo = image_format(
        "image",
        address,
        source_size("width"),
        source_size("height"),
        Vec::new(),
    );
    let item = post.item(photo, preview.and_then(preview_address));
    post.assemble(vec![item])
}

async fn resolve_video(
    listing: &Value,
    requested_url: &str,
    client: &reqwest::Client,
) -> Option<MediaMetadata> {
    let (_, source) = post_nodes(listing)?;
    let video = source
        .pointer("/secure_media/reddit_video")
        .or_else(|| source.pointer("/media/reddit_video"))?;
    let fallback_url = video
        .get("fallback_url")
        .and_then(Value::as_str)
        .filter(|url| url.starts_with("http"))?;
    let wants_audio = video.get("is_gif").and_then(Value::as_bool) != Some(true)
        && video.get("has_audio").and_then(Value::as_bool) != Some(false);
    let audio_url = if wants_audio {
        probe_reddit_audio(client, fallback_url).await
    } else {
        None
    };
    parse_video(listing, requested_url, audio_url)
}

async fn probe_reddit_audio(client: &reqwest::Client, fallback_url: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(fallback_url).ok()?;
    if parsed.host_str() != Some("v.redd.it") {
        return None;
    }
    let clean = fallback_url.split('?').next()?;
    let (base, _) = clean.rsplit_once('/')?;
    for name in ["DASH_AUDIO_128.mp4", "DASH_AUDIO_64.mp4", "DASH_audio.mp4"] {
        let candidate = format!("{base}/{name}");
        let ok = client
            .head(&candidate)
            .send()
            .await
            .is_ok_and(|response| response.status().is_success());
        if ok {
            return Some(candidate);
        }
    }
    None
}

fn parse_video(
    listing: &Value,
    requested_url: &str,
    audio_url: Option<String>,
) -> Option<MediaMetadata> {
    let (data, source) = post_nodes(listing)?;
    let video = source
        .pointer("/secure_media/reddit_video")
        .or_else(|| source.pointer("/media/reddit_video"))?;
    let fallback_url = video
        .get("fallback_url")
        .and_then(Value::as_str)
        .filter(|url| url.starts_with("http"))?;

    let dimension = |key: &str| {
        video
            .get(key)
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
            .filter(|value| *value > 0)
    };
    let width = dimension("width");
    let height = dimension("height");
    let quality_label = height
        .map(|h| format!("{h}p"))
        .unwrap_or_else(|| "Original".to_string());

    let mut formats = Vec::new();
    let has_audio_track = audio_url.is_some();
    formats.push(MediaFormat {
        id: "video".to_string(),
        kind: if has_audio_track {
            FormatKind::Video
        } else {
            FormatKind::Muxed
        },
        container: "mp4".to_string(),
        protocol: "https".to_string(),
        has_video: true,
        has_audio: false,
        width,
        height,
        fps: None,
        vcodec: Some("h264".to_string()),
        acodec: None,
        tbr: None,
        vbr: None,
        abr: None,
        filesize: None,
        filesize_approx: None,
        quality_label,
        watermarked: Some(false),
        note: None,
        needs_engine_download: false,
        language: None,
        language_preference: None,
        url: Some(fallback_url.to_string()),
        http_headers: Vec::new(),
    });
    if let Some(audio) = audio_url {
        formats.push(MediaFormat {
            id: "audio".to_string(),
            kind: FormatKind::Audio,
            container: "mp4".to_string(),
            protocol: "https".to_string(),
            has_video: false,
            has_audio: true,
            width: None,
            height: None,
            fps: None,
            vcodec: None,
            acodec: Some("aac".to_string()),
            tbr: None,
            vbr: None,
            abr: None,
            filesize: None,
            filesize_approx: None,
            quality_label: "Audio".to_string(),
            watermarked: None,
            note: None,
            needs_engine_download: false,
            language: None,
            language_preference: None,
            url: Some(audio),
            http_headers: Vec::new(),
        });
    }

    let post = post_info(data, requested_url);
    let thumbnail_url = source
        .pointer("/preview/images/0")
        .and_then(preview_address)
        .or_else(|| {
            data.get("thumbnail")
                .and_then(Value::as_str)
                .filter(|value| value.starts_with("http"))
                .map(str::to_string)
        });

    Some(MediaMetadata {
        url: post.url,
        canonical_url: post.canonical_url,
        platform: PlatformId::Reddit,
        platform_label: PlatformId::Reddit.label().to_string(),
        provider_id: PROVIDER_ID.to_string(),
        range_fetchable: true,
        media_kind: MediaKind::Video,
        title: post.title,
        creator: post.creator,
        description: post.description,
        thumbnail_url,
        duration_sec: video
            .get("duration")
            .and_then(Value::as_f64)
            .filter(|seconds| *seconds > 0.0),
        view_count: post.view_count,
        like_count: post.like_count,
        upload_date: post.upload_date,
        is_live: false,
        formats,
        entry_count: None,
        watermark_support: WatermarkSupport::NotApplicable,
        warnings: Vec::new(),
        entries: Vec::new(),
        tracks: Vec::new(),
        items: Vec::new(),
        music: None,
        listing: false,
        list_url: None,
        subtitles: Vec::new(),
        file_tags: Default::default(),
    })
}

/// External target of a link or rich-video post (e.g. RedGifs, Imgur) so the engine
/// does not have to scrape Reddit's blocked webpage to follow it.
fn external_media_url(listing: &Value) -> Option<String> {
    let (_, source) = post_nodes(listing)?;
    if source.get("is_self").and_then(Value::as_bool) == Some(true)
        || source.get("is_video").and_then(Value::as_bool) == Some(true)
        || source.get("is_gallery").and_then(Value::as_bool) == Some(true)
    {
        return None;
    }
    let address = source
        .get("url_overridden_by_dest")
        .or_else(|| source.get("url"))
        .and_then(Value::as_str)?;
    let info = detect::classify(address)?;
    if info.host == "reddit.com"
        || info.host.ends_with(".reddit.com")
        || info.host == "redd.it"
        || info.host.ends_with(".redd.it")
    {
        return None;
    }
    Some(address.to_string())
}

/// One item of a gallery: original image or animated media, plus a preview rendition.
fn gallery_item(post: &Post, media_id: &str, media: &Value) -> Option<MediaMetadata> {
    if media.get("status").and_then(Value::as_str) != Some("valid") {
        return None;
    }
    let kind = media.get("e").and_then(Value::as_str)?;
    if kind != "Image" && kind != "AnimatedImage" {
        return None;
    }

    let size = |key: &str| {
        media
            .pointer(&format!("/s/{key}"))
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
            .filter(|value| *value > 0)
    };
    let width = size("x");
    let height = size("y");

    // The largest rendition up to about screen width previews well and stays
    // well under the size a thumbnail may be.
    let preview = media
        .get("p")
        .and_then(Value::as_array)
        .and_then(|renditions| {
            renditions.iter().rfind(|rendition| {
                rendition
                    .get("x")
                    .and_then(Value::as_u64)
                    .is_some_and(|x| x <= 1080)
            })
        })
        .and_then(|rendition| rendition.get("u").and_then(Value::as_str))
        .map(str::to_string);

    if kind == "AnimatedImage" {
        if let Some(gif) = media
            .pointer("/s/gif")
            .and_then(Value::as_str)
            .filter(|url| url.starts_with("http"))
        {
            let mut photo = image_format("image", gif, width, height, Vec::new());
            photo.container = "gif".to_string();
            return Some(post.item(photo, preview));
        }
        if let Some(mp4) = media
            .pointer("/s/mp4")
            .and_then(Value::as_str)
            .filter(|url| url.starts_with("http"))
        {
            let format = MediaFormat {
                id: "video".to_string(),
                kind: FormatKind::Muxed,
                container: "mp4".to_string(),
                protocol: "https".to_string(),
                has_video: true,
                has_audio: false,
                width,
                height,
                fps: None,
                vcodec: Some("h264".to_string()),
                acodec: None,
                tbr: None,
                vbr: None,
                abr: None,
                filesize: None,
                filesize_approx: None,
                quality_label: height
                    .map(|h| format!("{h}p"))
                    .unwrap_or_else(|| "Original".to_string()),
                watermarked: Some(false),
                note: None,
                needs_engine_download: false,
                language: None,
                language_preference: None,
                url: Some(mp4.to_string()),
                http_headers: Vec::new(),
            };
            let mut item = post.item(format, preview);
            item.media_kind = MediaKind::Video;
            item.range_fetchable = true;
            return Some(item);
        }
    }

    let extension = match media.get("m").and_then(Value::as_str).unwrap_or("image/jpg") {
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => "jpg",
    };
    let photo = image_format(
        "image",
        format!("https://i.redd.it/{media_id}.{extension}"),
        width,
        height,
        Vec::new(),
    );
    Some(post.item(photo, preview))
}

fn preview_address(image: &Value) -> Option<String> {
    image
        .get("resolutions")
        .and_then(Value::as_array)
        .and_then(|renditions| {
            renditions.iter().rfind(|rendition| {
                rendition
                    .get("width")
                    .and_then(Value::as_u64)
                    .is_some_and(|w| w <= 1080)
            })
        })
        .and_then(|rendition| rendition.get("url").and_then(Value::as_str))
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MediaKind;

    #[test]
    fn recognises_the_addresses_a_post_is_shared_under() {
        let id = |url: &str| match post_address(url) {
            Some(PostAddress::Id(id)) => Some(id),
            _ => None,
        };
        assert_eq!(
            id("https://www.reddit.com/r/pics/comments/1wcv3i8/2977_drones/").as_deref(),
            Some("1wcv3i8")
        );
        assert_eq!(
            id("https://old.reddit.com/comments/haucpf/").as_deref(),
            Some("haucpf")
        );
        assert_eq!(
            id("https://www.reddit.com/gallery/1wcv3i8").as_deref(),
            Some("1wcv3i8")
        );
        assert_eq!(id("https://redd.it/haucpf").as_deref(), Some("haucpf"));
        assert_eq!(
            id("https://www.reddit.com/over18?dest=https%3A%2F%2Fwww.reddit.com%2Fr%2Ftest%2Fcomments%2F1abc2de%2Fpost%2F")
                .as_deref(),
            Some("1abc2de")
        );
        assert!(matches!(
            post_address("https://www.reddit.com/r/pics/s/AbCdEf123"),
            Some(PostAddress::Share)
        ));
        assert!(matches!(
            post_address("https://www.reddit.com/u/someone/s/AbCdEf123"),
            Some(PostAddress::Share)
        ));
        assert!(post_address("https://www.reddit.com/r/pics/").is_none());
        assert!(post_address("https://v.redd.it/abc123").is_none());
        assert!(post_address("https://notreddit.com/comments/abc/").is_none());
    }

    #[test]
    fn extracts_post_id_from_html_interstitial() {
        let html = r#"<link rel="canonical" href="https://www.reddit.com/r/test/comments/1xyz987/sample_post/">"#;
        assert_eq!(post_id_in_html(html).as_deref(), Some("1xyz987"));
    }

    fn listing(post: Value) -> Value {
        serde_json::json!([{ "data": { "children": [{ "data": post }] } }])
    }

    #[test]
    fn a_gallery_is_read_from_its_originals_in_order() {
        let post = serde_json::json!({
            "title": "2,977 drones recreated the Twin Towers",
            "author": "someone",
            "permalink": "/r/pics/comments/1wcv3i8/2977_drones/",
            "created_utc": 1789400000.0,
            "ups": 51000,
            "is_gallery": true,
            "gallery_data": { "items": [
                { "media_id": "h4ig7w2j7roh1" },
                { "media_id": "6xyjmv2j7roh1" },
                { "media_id": "gone" },
            ]},
            "media_metadata": {
                "6xyjmv2j7roh1": { "status": "valid", "e": "Image", "m": "image/jpg", "s": { "x": 960, "y": 600, "u": "https://preview.redd.it/6x.jpg?width=960" },
                    "p": [{ "x": 108, "u": "https://preview.redd.it/6x.jpg?width=108" }, { "x": 640, "u": "https://preview.redd.it/6x.jpg?width=640" }] },
                "h4ig7w2j7roh1": { "status": "valid", "e": "Image", "m": "image/png", "s": { "x": 2000, "y": 1500 } },
                "gone": { "status": "failed" },
            },
        });

        let gallery = parse_listing(&listing(post), "https://www.reddit.com/r/pics/comments/1wcv3i8/").unwrap();
        assert_eq!(gallery.media_kind, MediaKind::Gallery);
        assert_eq!(gallery.entry_count, Some(2));
        assert_eq!(gallery.canonical_url, "https://www.reddit.com/r/pics/comments/1wcv3i8/2977_drones/");
        assert_eq!(gallery.creator.as_deref(), Some("someone"));

        let first = &gallery.entries[0].formats[0];
        assert_eq!(first.url.as_deref(), Some("https://i.redd.it/h4ig7w2j7roh1.png"));
        assert_eq!(first.container, "png");
        assert_eq!(first.quality_label, "2000x1500");
        assert_eq!(
            gallery.entries[1].thumbnail_url.as_deref(),
            Some("https://preview.redd.it/6x.jpg?width=640")
        );
    }

    #[test]
    fn animated_gallery_items_use_their_real_gif_or_mp4_urls() {
        let post = serde_json::json!({
            "title": "Mixed gallery",
            "author": "someone",
            "permalink": "/r/test/comments/1anim/mixed/",
            "is_gallery": true,
            "gallery_data": { "items": [
                { "media_id": "gif1" },
                { "media_id": "mp41" },
            ]},
            "media_metadata": {
                "gif1": { "status": "valid", "e": "AnimatedImage", "m": "image/gif", "s": { "x": 640, "y": 480, "gif": "https://i.redd.it/gif1.gif" } },
                "mp41": { "status": "valid", "e": "AnimatedImage", "m": "image/gif", "s": { "x": 720, "y": 1280, "mp4": "https://preview.redd.it/mp41.mp4?s=1" } },
            },
        });

        let gallery = parse_listing(&listing(post), "https://www.reddit.com/r/test/comments/1anim/").unwrap();
        assert_eq!(gallery.entry_count, Some(2));
        assert_eq!(gallery.entries[0].media_kind, MediaKind::Image);
        assert_eq!(gallery.entries[0].formats[0].container, "gif");
        assert_eq!(gallery.entries[0].formats[0].url.as_deref(), Some("https://i.redd.it/gif1.gif"));
        assert_eq!(gallery.entries[1].media_kind, MediaKind::Video);
        assert_eq!(gallery.entries[1].formats[0].container, "mp4");
        assert_eq!(gallery.entries[1].formats[0].url.as_deref(), Some("https://preview.redd.it/mp41.mp4?s=1"));
    }

    #[test]
    fn an_image_post_is_its_picture() {
        let post = serde_json::json!({
            "title": "There is a crease",
            "author": "someone",
            "permalink": "/r/pics/comments/1wbx1wo/there_is_a_crease/",
            "post_hint": "image",
            "url": "https://i.redd.it/wbj4adhczjoh1.jpeg",
            "preview": { "images": [{
                "source": { "url": "https://preview.redd.it/wbj.jpeg?auto=webp", "width": 2732, "height": 1958 },
                "resolutions": [{ "url": "https://preview.redd.it/wbj.jpeg?width=640", "width": 640 }, { "url": "https://preview.redd.it/wbj.jpeg?width=1080", "width": 1080 }],
            }]},
        });

        let photo = parse_listing(&listing(post), "https://redd.it/1wbx1wo").unwrap();
        assert_eq!(photo.media_kind, MediaKind::Image);
        assert_eq!(photo.title, "There is a crease");
        assert_eq!(photo.formats[0].url.as_deref(), Some("https://i.redd.it/wbj4adhczjoh1.jpeg"));
        assert_eq!(photo.formats[0].container, "jpg");
        assert_eq!(photo.formats[0].quality_label, "2732x1958");
        assert_eq!(photo.thumbnail_url.as_deref(), Some("https://preview.redd.it/wbj.jpeg?width=1080"));
    }

    #[test]
    fn video_and_link_posts_are_left_to_the_engine() {
        let video = serde_json::json!({ "title": "v", "is_video": true, "post_hint": "hosted:video", "url": "https://v.redd.it/abc" });
        assert!(parse_listing(&listing(video), "https://redd.it/x").is_none());

        let link = serde_json::json!({ "title": "l", "post_hint": "link", "url": "https://example.com/article" });
        assert!(parse_listing(&listing(link), "https://redd.it/x").is_none());
    }

    #[test]
    fn reddit_video_fallback_and_external_links_are_extracted() {
        let video = serde_json::json!({
            "title": "Clip",
            "author": "someone",
            "permalink": "/r/test/comments/1vid/clip/",
            "is_video": true,
            "secure_media": {
                "reddit_video": {
                    "fallback_url": "https://v.redd.it/abc/DASH_720.mp4?source=fallback",
                    "width": 1280,
                    "height": 720,
                    "duration": 12
                }
            }
        });
        let parsed = parse_video(
            &listing(video),
            "https://www.reddit.com/r/test/s/share123",
            Some("https://v.redd.it/abc/DASH_AUDIO_128.mp4".into()),
        )
        .unwrap();
        assert_eq!(parsed.media_kind, MediaKind::Video);
        assert_eq!(parsed.formats.len(), 2);
        assert_eq!(parsed.formats[0].kind, FormatKind::Video);
        assert_eq!(parsed.formats[1].kind, FormatKind::Audio);

        let ext = serde_json::json!({
            "title": "External clip",
            "post_hint": "rich:video",
            "url_overridden_by_dest": "https://www.redgifs.com/watch/exampleclip"
        });
        assert_eq!(
            external_media_url(&listing(ext)).as_deref(),
            Some("https://www.redgifs.com/watch/exampleclip")
        );
    }
}
