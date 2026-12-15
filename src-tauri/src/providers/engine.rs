//! The engine-backed provider.
//!
//! Metadata and stream URLs come from yt-dlp, run as a separate process with an
//! argument vector -- the URL is never interpolated into a command string.
//! Everything the process prints is parsed here into the app's own model, so
//! nothing yt-dlp-shaped leaks into the UI.
//!
//! Stream URLs are deliberately *not* cached and never sent to the webview:
//! they are signed and short-lived, so they are re-resolved immediately before
//! a download starts.
//!
//! The engine is a video tool. A photo post is, to it, a post with no video --
//! an error by default. It is asked to report such posts instead, and on the
//! platforms that publish photos the pictures it lists as thumbnails are then
//! offered as what they are.

use std::path::Path;

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::model::{
    Chapter, FileTags, FormatKind, MediaFormat, MediaKind, MediaMetadata, PlatformId, SourceContext, SubtitleTrack,
    TrackSummary, WatermarkSupport,
};
use crate::providers::{self, captured, detect};
use crate::settings::Settings;
use crate::{bridge, log_debug, logging, net, paths, process, tools};

pub const PROVIDER_ID: &str = "engine";

/// The most of a playlist or channel that is listed. Past this the list is no
/// longer something a person picks from.
const LIST_LIMIT: u32 = 1000;

pub struct EngineProvider;

impl EngineProvider {
    pub fn id(&self) -> &'static str {
        PROVIDER_ID
    }

    /// The engine supports well over a thousand sites, so it claims any http
    /// URL. `registry` still tries the direct-file provider first.
    pub fn can_handle(&self, url: &str) -> bool {
        detect::classify(url).is_some()
    }

    /// A channel's front page lists its tabs, not its videos, so its first tab
    /// is read instead: the videos, where the channel has any.
    pub async fn analyze(
        &self,
        url: &str,
        settings: &Settings,
        source: Option<&SourceContext>,
    ) -> AppResult<MediaMetadata> {
        let metadata = self.read(url, settings, source).await?;
        match metadata.list_url.as_deref().filter(|_| metadata.listing) {
            Some(tab) => self.read(tab, settings, source).await,
            None => Ok(metadata),
        }
    }

    async fn read(
        &self,
        url: &str,
        settings: &Settings,
        source: Option<&SourceContext>,
    ) -> AppResult<MediaMetadata> {
        let engine = tools::require_engine()?;
        let mut args = base_args(settings);
        // A post without a stream is reported rather than refused, so its
        // photos can be offered. Why it has no stream -- a premiere that has
        // not started, DRM -- then arrives as a warning, and warnings are
        // what explain a link that turns out to have nothing to download.
        args.retain(|arg| arg != "--no-warnings");
        // The page a handed-over link was playing on, asked for the way the
        // browser asked. The engine then reports the same headers on every
        // format it lists, which is what carries them on to a native download.
        args.extend(header_args(
            &source.map(SourceContext::headers).unwrap_or_default(),
        ));
        args.push("--ignore-no-formats-error".into());
        args.push("--no-playlist".into());
        // Without this every video of a list is read in full before anything
        // is shown, which on a channel is many minutes. It changes nothing for
        // one video, or for a post that carries its items whole.
        args.push("--flat-playlist".into());
        args.push("--playlist-items".into());
        args.push(format!("1:{LIST_LIMIT}"));
        args.push("-J".into());
        let captured = source
            .map(|source| captured::prepare(url, source))
            .transpose()?
            .flatten();
        if let Some(file) = &captured {
            args.extend(file.args());
        }

        // The first look at any link is taken with no YouTube or TikTok session
        // behind it, which is why the overwhelming majority of downloads --
        // public video -- never cause those stored cookies to be written to
        // disk at all. The other-site session is the exception, lent from the
        // first look on, and only to a link on the site the user just pressed
        // İndir for (see `bridge::lends_other`) -- by the address, or by the
        // page a handed-over link came from, which is why `source` matters
        // here. No refusal from such a site names a sign-in plainly enough to
        // wait for one, and the extension sent that jar for this very link.
        // TikTok, Reddit and X take their own session from the first look
        // when the browser lends one, and so does YouTube with the "use the
        // session first" setting on (`bridge::first_lease`).
        let other = bridge::first_lease(
            settings,
            url,
            source.and_then(|source| source.page_url.as_deref()),
        );
        let own_session = other.as_ref().is_some_and(bridge::CookieLease::is_own_site);
        let other_jar = other
            .as_ref()
            .map(|lease| lease.path().to_string_lossy().into_owned());
        let output = run_engine(&engine, &args, url, other_jar.as_deref()).await?;
        let mut result = interpret(&output, url);
        // A wall that stands with the account behind it is that account's.
        if own_session {
            result = result.map_err(AppError::after_session);
        }
        if let Some(lease) = &other {
            // A run that used it and was refused is not repeated with it: the
            // engine tries once, and the queue's own repeats of this download
            // go without the jar that was refused (`CookieLease::refused`).
            match &result {
                Ok(_) => lease.fold_back(),
                Err(err) => lease.refused(url, err),
            }
        }

        // The site's own session refused is not the end of it: a session the
        // site has stopped honouring, or one it serves a post differently to,
        // still leaves the post as anyone sees it. Asked once more with none;
        // what the session run said stands if that fails too.
        if own_session && matches!(&result, Err(err) if !matches!(err, AppError::Canceled)) {
            let plain = run_engine(&engine, &args, url, None).await?;
            if let Ok(found) = interpret(&plain, url) {
                result = Ok(found);
            }
        }

        if let (false, Err(refusal)) = (own_session, &result) {
            if let Some(session) = session_for(refusal, url, settings) {
                let jar = session.path().to_string_lossy().into_owned();
                let retried = run_engine(&engine, &args, url, Some(jar.as_str())).await?;
                // A wall that stands with the session behind it is told apart
                // from the one that asked for it, and is not offered again.
                result = interpret(&retried, url).map_err(AppError::after_session);

                // Only after the run that worked: folding back a jar the engine
                // rewrote while still being refused would store a signed-out
                // session over a good one.
                if result.is_ok() {
                    session.fold_back();
                }
            }
        }

        result
    }
}

/// One result of a search the engine ran, as its flat listing gives it.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    pub id: String,
    pub url: String,
    pub title: String,
    pub duration_sec: Option<f64>,
    pub channel: Option<String>,
    pub channel_id: Option<String>,
    pub view_count: Option<u64>,
    pub thumbnail_url: Option<String>,
}

/// Run a search the engine understands -- `ytsearch10:words`, or the address
/// of a results page -- and list what it found, without reading any of it.
pub async fn search(query: &str, limit: u32, settings: &Settings) -> AppResult<Vec<SearchHit>> {
    let engine = tools::require_engine()?;
    let mut args = base_args(settings);
    args.extend([
        "--flat-playlist".to_string(),
        "--playlist-items".to_string(),
        format!("1:{}", limit.max(1)),
        "-J".to_string(),
    ]);
    let output = run_engine(&engine, &args, query, None).await?;
    if !output.success() {
        return Err(classify_engine_error(&output.stderr));
    }
    let root: Value = serde_json::from_str(output.stdout.trim())
        .map_err(|err| AppError::Parse(format!("the engine returned unreadable JSON: {err}")))?;
    Ok(search_hits(&root))
}

fn search_hits(root: &Value) -> Vec<SearchHit> {
    root.get("entries")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let id = entry.get("id").and_then(Value::as_str)?.to_string();
            let url = entry
                .get("url")
                .and_then(Value::as_str)
                .filter(|url| url.starts_with("http"))
                .map(str::to_string)
                .unwrap_or_else(|| format!("https://www.youtube.com/watch?v={id}"));
            let text = |key: &str| {
                entry
                    .get(key)
                    .and_then(Value::as_str)
                    .filter(|value| !value.trim().is_empty())
                    .map(str::to_string)
            };
            let thumbnail_url = entry
                .get("thumbnails")
                .and_then(Value::as_array)
                .and_then(|list| {
                    list.iter()
                        .filter(|item| item.get("url").and_then(Value::as_str).is_some_and(|url| url.starts_with("http")))
                        .max_by_key(|item| item.get("width").and_then(Value::as_u64).unwrap_or(0))
                })
                .and_then(|item| item.get("url").and_then(Value::as_str))
                .map(str::to_string)
                .or_else(|| text("thumbnail"));
            Some(SearchHit {
                title: text("title")?,
                channel: text("channel").or_else(|| text("uploader")),
                channel_id: text("channel_id"),
                duration_sec: entry.get("duration").and_then(Value::as_f64),
                view_count: entry.get("view_count").and_then(Value::as_u64),
                thumbnail_url,
                id,
                url,
            })
        })
        .collect()
}

/// What a finished engine run means: the media it described, or the reason
/// there is none.
///
/// The reason has to be worked out here rather than from the exit status,
/// because a refusal reaches this code in two shapes. yt-dlp exits non-zero
/// when it refuses outright, but `--ignore-no-formats-error` -- which is what
/// lets a photo post be reported instead of refused -- downgrades the
/// members-only wall to a warning on a run that exits 0 and prints JSON with an
/// empty format list. That second shape is the one the browser link exists for,
/// so deciding on the exit code alone would leave the session unreachable for
/// exactly the videos it was stored to reach.
fn interpret(output: &process::CapturedOutput, url: &str) -> AppResult<MediaMetadata> {
    if !output.success() {
        return Err(naming_the_site(classify_engine_error(&output.stderr), url));
    }

    let root: Value = serde_json::from_str(output.stdout.trim())
        .map_err(|err| AppError::Parse(format!("the engine returned unreadable JSON: {err}")))?;

    parse_result(&root, url)
        .map_err(|err| naming_the_site(explain_missing_streams(err, &output.stderr), url))
}

/// One engine run: the shared arguments, a cookie jar when the caller has one
/// to lend, and the URL last.
///
/// Run as a family, so that a caller who stops waiting -- the browser link's
/// host gives a preview a fixed time -- ends the engine rather than leaving it
/// to finish reading, and to write a lent session back to disk, on its own.
async fn run_engine(
    engine: &Path,
    args: &[String],
    url: &str,
    cookies: Option<&str>,
) -> AppResult<process::CapturedOutput> {
    let mut args = args.to_vec();
    if let Some(jar) = cookies {
        args.push("--cookies".to_string());
        args.push(jar.to_string());
    }
    args.push(url.to_string());
    process::run_tree(engine, &args).await
}

/// Whether a refusal is the kind `site`'s stored browser session could answer.
///
/// Kept apart from `session_for` so the decision can be tested on its own: the
/// function around it ends in a lease, and a test run has no session to lease.
fn worth_a_session(err: &AppError, site: bridge::Site) -> bool {
    match site {
        bridge::Site::Youtube => match err {
            AppError::MembershipRequired { .. } | AppError::Forbidden { .. } => true,
            // A video whose real formats the engine could not reach is reported
            // as having only images, because the storyboards are all that
            // survive the attempt. On YouTube that is another face of the same
            // wall; anywhere else it is a genuine picture post, which is why
            // this is only ever consulted for YouTube.
            AppError::Engine(detail) => detail
                .to_ascii_lowercase()
                .contains("only images are available"),
            _ => false,
        },
        // TikTok says plainly when a sign-in helps. Its 403s, its rate limits
        // and its IP blocks are walls in front of everyone, and spending the
        // account on them only puts it in front of the rate limiter. That also
        // keeps YouTube's "only images" reading off TikTok's photo posts.
        bridge::Site::Tiktok => matches!(
            err,
            AppError::TiktokSignIn {
                session_tried: false,
                ..
            }
        ),
        // Lent on the first run when there is one (`bridge::first_lease`).
        bridge::Site::Reddit | bridge::Site::X | bridge::Site::Threads => false,
        // Lent on the first run or not at all (`bridge::other_lease`); no
        // refusal is a reason to try it a second time.
        bridge::Site::Other => false,
    }
}

/// The browser session to repeat a failed run with, if repeating it is worth
/// anything.
///
/// Three conditions, all of them cheap and all of them necessary. The address
/// has to be on a site the link lends a session for, and the session lent is
/// that site's own, so one site's cookies are never sent anywhere they do not
/// belong. The failure has to be a wall that site's signed-in viewer could be
/// past -- a membership or the broader refusal the engine gives when it cannot
/// tell who is asking on YouTube, TikTok's own sign-in wall on TikTok. And a
/// fresh session for that site has to actually exist, which it does not for
/// the user who never connected a browser or never turned that site's switch
/// on.
///
/// The caller runs this once and only once. A second refusal with the session
/// attached is a wall the browser cannot pass either, and grinding at it would
/// spend a real login on a video that is not going to be served.
///
/// Never the other-site session: `Site::for_url` names YouTube and TikTok
/// alone, so an address that was lent that session on its first run -- which
/// is never one of theirs -- has nothing to retry with here.
pub fn session_for(err: &AppError, url: &str, settings: &Settings) -> Option<bridge::CookieLease> {
    let site = bridge::Site::for_url(url)?;
    if !worth_a_session(err, site) {
        return None;
    }
    bridge::lease(settings, site)
}

/// Request headers as engine arguments: `--referer` for the page a stream
/// belongs to and `--add-header Name:Value` for the rest.
///
/// Placed after `base_args`, never inside it: `search` shares those and has
/// no page behind it. Being later also lets a browser's own User-Agent win
/// over the one from Settings, because the engine keeps the last value it is
/// given for a header -- and a stream a page fetched is the stream that
/// browser was allowed to fetch.
pub fn header_args(headers: &[(String, String)]) -> Vec<String> {
    let mut args = Vec::new();
    for (name, value) in headers {
        if name.eq_ignore_ascii_case("referer") {
            args.push("--referer".to_string());
            args.push(value.clone());
        } else {
            args.push("--add-header".to_string());
            args.push(format!("{name}:{value}"));
        }
    }
    args
}

/// Arguments shared by every engine invocation.
pub fn base_args(settings: &Settings) -> Vec<String> {
    let mut args = vec![
        // Ignore any yt-dlp config the machine happens to have, so behaviour
        // does not silently differ between installs.
        "--ignore-config".to_string(),
        "--no-warnings".to_string(),
        "--no-progress".to_string(),
        "--no-colors".to_string(),
        "--retries".to_string(),
        "3".to_string(),
        "--extractor-retries".to_string(),
        "2".to_string(),
        "--socket-timeout".to_string(),
        settings.network_timeout_sec.to_string(),
    ];

    if let Ok(cache) = paths::cache_dir() {
        args.push("--cache-dir".to_string());
        args.push(cache.join("engine").to_string_lossy().into_owned());
    }

    if let Some(proxy) = settings.proxy_url.as_deref() {
        args.push("--proxy".to_string());
        args.push(proxy.to_string());
    }

    if let Some(agent) = settings.custom_user_agent.as_deref() {
        args.push("--add-header".to_string());
        args.push(format!("User-Agent:{agent}"));
    }

    // YouTube's player has to be run through JavaScript before most formats
    // are offered. yt-dlp only looks for Deno by default, which a phone does
    // not have; the APK carries QuickJS for this.
    #[cfg(target_os = "android")]
    {
        args.push("--js-runtimes".to_string());
        args.push(format!(
            "quickjs:{}",
            crate::android::quickjs_binary().display()
        ));
    }

    #[cfg(not(target_os = "android"))]
    if let Some(runtime) = js_runtime() {
        args.push("--js-runtimes".to_string());
        args.push(runtime);
    }

    args
}

/// A JavaScript engine for the desktop, if the machine has one.
///
/// This matters far more for a signed-in request than for an anonymous one.
/// Without cookies YouTube is read through a player client whose formats need
/// no deciphering; an authenticated request is answered with formats that do,
/// and with no runtime to decipher them yt-dlp discards every one and leaves
/// only the storyboard images behind. What reaches the user then is "only
/// images are available" -- on precisely the members-only video the browser
/// link was connected for.
///
/// yt-dlp finds Deno by itself and nothing else, so anything else has to be
/// named.
///
/// What discovery settled on wins, and discovery prefers the copy this app
/// installed over anything on PATH. A machine that already had Deno or Node
/// downloads nothing -- its own copy is found, reported as present, and no
/// install is ever offered -- while a machine that had none uses the one the
/// user installed here. The PATH search below only answers before the first
/// discovery pass has published, the one moment the managed copy is invisible.
#[cfg(not(target_os = "android"))]
fn js_runtime() -> Option<String> {
    tools::js_runtime_path()
        .as_deref()
        .and_then(runtime_spec)
        .or_else(path_runtime)
}

/// Which runtime a path holds, in the `kind:path` pair yt-dlp is given. The
/// program names itself: `deno.exe` is a Deno.
#[cfg(not(target_os = "android"))]
fn runtime_spec(path: &Path) -> Option<String> {
    let name = path.file_stem()?.to_str()?;
    Some(format!("{name}:{}", path.display()))
}

/// Whatever the machine already had. Looked up once: this runs for every
/// invocation, and PATH does not change underneath a running app.
#[cfg(not(target_os = "android"))]
fn path_runtime() -> Option<String> {
    static FOUND: once_cell::sync::OnceCell<Option<String>> = once_cell::sync::OnceCell::new();

    FOUND
        .get_or_init(|| {
            ["deno", "node", "bun"].iter().find_map(|name| {
                let path = process::which(name)?;
                Some(format!("{name}:{}", path.display()))
            })
        })
        .clone()
}

pub fn engine_binary() -> AppResult<std::path::PathBuf> {
    tools::require_engine()
}

/// Turn the engine's diagnostic text into the app's error taxonomy. The raw
/// text is preserved as the technical detail; only the classification is used
/// to decide what the user is shown.
pub fn classify_engine_error(stderr: &str) -> AppError {
    let lower = stderr.to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|needle| lower.contains(needle));

    // Ordered most-specific first: "http error 404" has to be recognised before
    // the broader 4xx check, and a missing extractor before anything else.
    if has(&["unsupported url", "no suitable extractor", "is not a valid url"]) {
        return AppError::Unsupported(first_error_line(stderr));
    }

    // "You have requested downloading the video partially, but ffmpeg is not
    // installed. Aborting." A ranged fetch checks for FFmpeg before it spawns
    // anything, so this should never arrive from there; it is here for the
    // paths that did not check, where the alternative is the engine's own
    // sentence in a card offering to try again.
    if has(&["downloading the video partially, but ffmpeg is not installed"]) {
        return AppError::FfmpegMissing;
    }

    // A request that never reached the source says nothing about the media.
    // It goes ahead of the checks below, which look for words such as "geo" or
    // "paid" that the id quoted in the same line could happen to contain.
    if net::is_lookup_failure(stderr) || has(&["network is unreachable"]) {
        return AppError::Network(first_error_line(stderr));
    }

    // Encryption the engine will not touch: Widevine, PlayReady, FairPlay.
    // The same answer the services on `detect`'s list get before anything
    // runs, and like theirs not one a retry changes. Whole phrases only -- the
    // three letters alone turn up inside video ids.
    if has(&["drm protected", "drm-protected", "drm protection", "protected by drm"]) {
        return AppError::Protected(UNNAMED_SITE.to_string());
    }

    // Ahead of the not-found words: TikTok's region refusal arrives as "Video
    // not available, status code 10231", its page naming it
    // `cross_border_violation`.
    if has(&[
        "status code 10231",
        "cross_border",
        "not available in your country",
        "not available in your region",
        "not made this video available in your country",
        "geo restricted",
        "geo-restricted",
    ]) {
        return AppError::RegionBlocked(first_error_line(stderr));
    }

    if has(&[
        "http error 404",
        "http error 410",
        "video unavailable",
        "has been removed",
        "no longer available",
        "does not exist",
    ]) {
        return AppError::NotFound {
            status: 404,
            detail: first_error_line(stderr),
        };
    }

    // A bot check and a membership wall are different walls, and one run can
    // mention both -- a warning about a missing proof-of-origin token above the
    // real refusal. Only the reported error decides, and a bot check decides
    // first: a request YouTube would not answer at all never got as far as
    // asking who the viewer is, and telling someone the browser they have just
    // connected is at fault is the worst answer this feature could give.
    let reported = first_error_line(stderr).to_ascii_lowercase();
    if ["not a bot", "po token", "po_token", "proof of origin"]
        .iter()
        .any(|needle| reported.contains(needle))
    {
        return AppError::Forbidden {
            status: 403,
            detail: first_error_line(stderr),
        };
    }

    // The membership wall, in the words YouTube itself uses and yt-dlp passes
    // through: "Join this channel to get access to members-only content like
    // this video", and for a tiered channel "This video is available to this
    // channel's members on level: <tier>". Recognised ahead of the broad
    // refusal below because it is the one case the app can do something about.
    if has(&[
        "members-only",
        "members only",
        "join this channel",
        "channel's members",
        "members on level",
    ]) {
        return AppError::MembershipRequired {
            detail: first_error_line(stderr),
        };
    }

    // TikTok's sign-in wall. The broad check below would file it as "forbidden",
    // with nothing to offer; a TikTok session is the one thing that answers it,
    // and on the desktop the browser can lend one. Only the reported line and
    // only TikTok's extractors decide, so another site's "log in" stays what it
    // was.
    if reported.contains("[tiktok")
        && TIKTOK_SIGN_IN_WALLS
            .iter()
            .any(|wall| reported.contains(wall))
    {
        return AppError::TiktokSignIn {
            detail: first_error_line(stderr),
            session_tried: false,
        };
    }

    // Everything else that means "you are not allowed to see this", including
    // the engine's own suggestion to supply cookies or credentials. The caller
    // may repeat one of these with a linked browser's session behind it, but
    // only where one is stored and only once; a refusal that survives that is
    // reported as it stands.
    if has(&[
        "http error 401",
        "http error 402",
        "http error 403",
        "http error 429",
        "sign in",
        "sign-in",
        "signed in",
        "log in",
        "logged in",
        "logged-in",
        "login required",
        "credentials",
        "--cookies",
        "requires authentication",
        "private",
        "members",
        "premium",
        "subscriber",
        "paid",
        "purchase",
        "not available in your",
        "geo",
    ]) || (lower.contains("age") && lower.contains("confirm"))
    {
        return AppError::Forbidden {
            status: 403,
            detail: first_error_line(stderr),
        };
    }

    if has(&[
        "unable to download",
        "connection",
        "timed out",
        "temporary failure",
        "getaddrinfo",
        "network is unreachable",
    ]) {
        return AppError::Network(first_error_line(stderr));
    }

    AppError::Engine(first_error_line(stderr))
}

/// TikTok's own words for a post only a signed-in viewer gets, as the engine
/// passes them through (`yt_dlp/extractor/tiktok.py`, 2026.08.19): a creator's
/// audience controls, a private post or account, and TikTok sending the
/// request to its login page. Matched lowercase, against the reported line.
const TIKTOK_SIGN_IN_WALLS: &[&str] = &[
    "comfortable for some audiences",
    "log in for access",
    "log into an account that has access",
    "requiring login for access",
];

/// What a protection the engine reported is reported against until the caller,
/// which knows the address, names the site.
pub(super) const UNNAMED_SITE: &str = "this site";

/// Put the site's name on a protection the engine reported without one. Its
/// own words never say which site it was reading.
pub fn naming_the_site(err: AppError, url: &str) -> AppError {
    match err {
        AppError::Protected(name) if name == UNNAMED_SITE => AppError::Protected(site_name(url)),
        other => other,
    }
}

fn site_name(url: &str) -> String {
    detect::classify(url)
        .map(|info| info.host.trim_start_matches("www.").to_string())
        .unwrap_or_else(|| UNNAMED_SITE.to_string())
}

/// Warnings the engine prints about any post without a stream. They say that
/// there is nothing, not why.
const NO_STREAM_NOTES: &[&str] = &[
    "no video formats found",
    "requested format is not available",
    "falling back on generic information extractor",
];

/// A platform's own way of saying a post has no video, which on a post whose
/// photos could not be read either is simply "nothing to download here".
const NO_VIDEO_NOTES: &[&str] = &["there is no video in this post", "no video could be found"];

/// Put the engine's own reason on a link that turned out to have no stream.
///
/// Asked to report such links rather than fail on them, the engine gives its
/// reason as a warning instead of an error. The last specific one is it; with
/// none, the plain "nothing to download" stands.
fn explain_missing_streams(err: AppError, stderr: &str) -> AppError {
    if !matches!(err, AppError::Unsupported(_)) {
        return err;
    }
    let Some(reason) = stderr
        .lines()
        .rev()
        .filter_map(|line| line.trim().strip_prefix("WARNING:"))
        .map(str::trim)
        .find(|note| {
            let lower = note.to_ascii_lowercase();
            !note.is_empty() && !NO_STREAM_NOTES.iter().any(|generic| lower.contains(generic))
        })
    else {
        return err;
    };

    let lower = reason.to_ascii_lowercase();
    if NO_VIDEO_NOTES.iter().any(|note| lower.contains(note)) {
        AppError::Unsupported(logging::redact(reason).chars().take(600).collect())
    } else {
        classify_engine_error(&format!("ERROR: {reason}"))
    }
}

/// The one line of the engine's output that explains the failure, cut down to
/// something safe to hand out.
///
/// Every error the user sees carries this text, and the error card has a Copy
/// button that ends up in public issue trackers -- so a run that was given the
/// browser's session must not be able to put any of it there.
fn first_error_line(stderr: &str) -> String {
    let line = stderr
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("ERROR:") || line.starts_with("error:"))
        .or_else(|| stderr.lines().map(str::trim).find(|line| !line.is_empty()))
        .unwrap_or("the engine reported no detail");

    logging::redact(line).chars().take(600).collect()
}

// -- JSON -> model ---------------------------------------------------------

/// What the engine printed for a link: one piece of media, or -- for a
/// carousel, gallery or album -- a playlist of them.
///
/// An item nothing can be downloaded from is left out of a gallery rather
/// than failing the whole post. Positions therefore count the items that can
/// be downloaded, which is also the number the interface shows.
pub fn parse_result(root: &Value, requested_url: &str) -> AppResult<MediaMetadata> {
    if root.get("_type").and_then(Value::as_str) != Some("playlist") {
        let mut metadata = parse_metadata(root, requested_url)?;
        metadata.list_url = detect::list_of(requested_url);
        return Ok(metadata);
    }

    let entries = root.get("entries").and_then(Value::as_array);
    let linked = |types: &[&str]| {
        entries.into_iter().flatten().find(|entry| {
            entry.get("_type").and_then(Value::as_str).is_some_and(|kind| types.contains(&kind))
        })
    };
    // A list of lists: reading its first tab is the caller's.
    if let Some(tab) = linked(&["playlist"]).and_then(|tab| tab.get("webpage_url")).and_then(Value::as_str) {
        return Ok(MediaMetadata {
            listing: true,
            list_url: Some(tab.to_string()),
            ..listed(requested_url, requested_url)
        });
    }
    if linked(&["url", "url_transparent"]).is_some() {
        return parse_listing(root, requested_url);
    }

    let mut items = Vec::new();
    // A lighter picture of each photo for the grid it is picked from, kept in
    // step with `items`: an item left out is left out of both. Only photos:
    // a video's poster is already small, and on YouTube the smallest sharp one
    // is letterboxed, which a square tile would show as bars.
    let mut grid = Vec::new();
    let mut first_error = None;
    for entry in root.get("entries").and_then(Value::as_array).into_iter().flatten() {
        match parse_metadata(entry, requested_url) {
            Ok(item) => {
                grid.push(if item.media_kind == MediaKind::Image { grid_thumbnail(entry) } else { None });
                items.push(item);
            }
            Err(err) => {
                log_debug!("engine", "skipping an item with nothing to download: {err}");
                first_error.get_or_insert(err);
            }
        }
    }

    let title = root.get("title").and_then(Value::as_str).map(str::to_string);
    let canonical_url = root.get("webpage_url").and_then(Value::as_str).map(str::to_string);
    let mut post = providers::gallery(title, canonical_url, items).ok_or_else(|| {
        first_error.unwrap_or_else(|| AppError::Unsupported("the source returned no media".into()))
    })?;
    // The entries keep their originals: a task row and its history entry show
    // one picture at a time, and larger.
    for (item, small) in post.items.iter_mut().zip(grid) {
        if let Some(small) = small {
            item.thumbnail_url = Some(small);
        }
    }
    Ok(post)
}

/// A playlist or channel as the flat listing gives it: links, each with what
/// the listing happens to say of it. Each is read when its own download starts.
fn parse_listing(root: &Value, requested_url: &str) -> AppResult<MediaMetadata> {
    let entries = root.get("entries").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    let rows: Vec<MediaMetadata> = entries.iter().filter_map(|entry| listed_row(entry, requested_url)).collect();
    if rows.is_empty() {
        return Err(AppError::Unsupported("the source returned no media".into()));
    }
    // The source's own count takes in videos gone private, so it only says
    // more than the rows do where the list really was cut short.
    let stated = root.get("playlist_count").and_then(Value::as_u64).map(|count| count as u32);
    let entry_count = stated.filter(|_| entries.len() >= LIST_LIMIT as usize).unwrap_or(rows.len() as u32);

    let text = |key: &str| root.get(key).and_then(Value::as_str).filter(|value| !value.trim().is_empty());
    let tracks = rows
        .iter()
        .enumerate()
        .map(|(index, row)| TrackSummary {
            position: index as u32 + 1,
            title: row.title.clone(),
            artists: row.creator.clone().unwrap_or_default(),
            duration_sec: row.duration_sec,
            url: Some(row.canonical_url.clone()),
        })
        .collect();

    let canonical = text("webpage_url").unwrap_or(requested_url);
    Ok(MediaMetadata {
        media_kind: MediaKind::Gallery,
        title: text("title").unwrap_or("Untitled").to_string(),
        creator: ["uploader", "channel"].iter().find_map(|key| text(key)).map(str::to_string),
        thumbnail_url: pick_thumbnail(root).or_else(|| rows.iter().find_map(|row| row.thumbnail_url.clone())),
        entry_count: Some(entry_count),
        listing: true,
        tracks,
        entries: rows,
        ..listed(requested_url, canonical)
    })
}

/// One row of a listing, or `None` for a video gone private or deleted, which
/// a listing shows with no title and an address that is only an id. Some
/// sources give no titles at all, and there the address is a readable name.
fn listed_row(entry: &Value, requested_url: &str) -> Option<MediaMetadata> {
    let text = |key: &str| entry.get(key).and_then(Value::as_str).filter(|value| !value.trim().is_empty());
    let link = text("url").filter(|url| url.starts_with("http")).or_else(|| text("webpage_url"))?;
    let title = text("title")
        .filter(|title| !matches!(*title, "[Private video]" | "[Deleted video]"))
        .map(str::to_string)
        .or_else(|| title_in_address(link))?;
    Some(MediaMetadata {
        title,
        creator: ["channel", "uploader"].iter().find_map(|key| text(key)).map(str::to_string),
        thumbnail_url: pick_thumbnail(entry),
        duration_sec: entry.get("duration").and_then(Value::as_f64),
        media_kind: MediaKind::Video,
        ..listed(requested_url, link)
    })
}

/// `/forss/city-ports` as "city ports". An address that keeps its id in the
/// query says nothing a person could read.
fn title_in_address(link: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(link).ok()?;
    if parsed.query().is_some() {
        return None;
    }
    let slug = parsed.path_segments()?.rev().find(|segment| !segment.is_empty())?;
    Some(slug.replace(['-', '_'], " "))
}

/// Metadata with no streams, which is all a list and its rows are.
fn listed(requested_url: &str, canonical_url: &str) -> MediaMetadata {
    let platform = detect::detect_platform(requested_url);
    MediaMetadata {
        url: canonical_url.to_string(),
        canonical_url: canonical_url.to_string(),
        platform,
        platform_label: platform.label().to_string(),
        provider_id: PROVIDER_ID.to_string(),
        media_kind: MediaKind::Gallery,
        title: String::new(),
        creator: None,
        description: None,
        thumbnail_url: None,
        duration_sec: None,
        view_count: None,
        like_count: None,
        upload_date: None,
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

pub fn parse_metadata(node: &Value, requested_url: &str) -> AppResult<MediaMetadata> {
    let platform = detect::detect_platform(requested_url);

    let title = node
        .get("title")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(str::to_string)
        .or_else(|| caption_line(node))
        .unwrap_or_else(|| "Untitled".to_string());

    let creator = ["uploader", "channel", "creator", "artist", "uploader_id"]
        .iter()
        .find_map(|key| node.get(*key).and_then(Value::as_str))
        .filter(|value| !value.trim().is_empty())
        .map(str::to_string);

    let mut formats: Vec<MediaFormat> = node
        .get("formats")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(parse_format).collect())
        .unwrap_or_default();

    // Some extractors return a single stream at the top level with no formats
    // array at all (many image posts, and a few simple video hosts).
    if formats.is_empty() {
        if let Some(single) = parse_format(node) {
            formats.push(single);
        }
    }

    // A photo post: pictures and no stream. What the engine lists as its
    // thumbnails are the photo itself, in several sizes.
    if formats.is_empty() && is_photo_post(node, platform) {
        if let Some(photo) = best_image(node) {
            formats.push(photo);
        }
    }

    if formats.is_empty() {
        // The engine says outright when a video sits behind a channel
        // membership, and reading that field beats recognising an English
        // warning line that changes between releases and is not written in the
        // user's language either.
        if node.get("availability").and_then(Value::as_str) == Some("subscriber_only") {
            return Err(AppError::MembershipRequired {
                detail: "this video is for members of the channel".into(),
            });
        }

        // A stream the engine found and will not decrypt. "No downloadable
        // stream" would read as something to report; this is the real answer.
        if node.get("_has_drm").and_then(Value::as_bool) == Some(true) {
            return Err(AppError::Protected(site_name(requested_url)));
        }

        return Err(AppError::Unsupported(
            "the source offered no downloadable stream".into(),
        ));
    }

    let (watermark_support, _) = apply_watermark_flags(platform, &mut formats);
    sort_formats(&mut formats);

    let is_live = node
        .get("is_live")
        .and_then(Value::as_bool)
        .or_else(|| {
            node.get("live_status")
                .and_then(Value::as_str)
                .map(|status| status == "is_live")
        })
        .unwrap_or(false);

    let media_kind = infer_media_kind(&formats, node);
    let title = if media_kind == MediaKind::Image {
        photo_title(title, node, creator.as_deref())
    } else {
        title
    };

    // Only notes the UI cannot infer for itself belong here. A live stream, for
    // instance, is already obvious from `is_live` and gets its own badge.
    let warnings = Vec::new();

    Ok(MediaMetadata {
        url: requested_url.to_string(),
        canonical_url: node
            .get("webpage_url")
            .and_then(Value::as_str)
            .unwrap_or(requested_url)
            .to_string(),
        platform,
        platform_label: platform.label().to_string(),
        provider_id: PROVIDER_ID.to_string(),
        media_kind,
        title,
        creator,
        description: node
            .get("description")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .map(|value| value.chars().take(600).collect()),
        thumbnail_url: pick_thumbnail(node),
        duration_sec: node.get("duration").and_then(Value::as_f64),
        view_count: node.get("view_count").and_then(Value::as_u64),
        like_count: node.get("like_count").and_then(Value::as_u64),
        upload_date: node
            .get("upload_date")
            .and_then(Value::as_str)
            .map(str::to_string),
        is_live,
        range_fetchable: range_fetchable(&formats, is_live, node),
        formats,
        entry_count: None,
        watermark_support,
        warnings,
        entries: Vec::new(),
        tracks: Vec::new(),
        items: Vec::new(),
        music: None,
        listing: false,
        list_url: None,
        subtitles: parse_subtitles(node),
        file_tags: parse_file_tags(node),
    })
}

/// What the engine says of a recording beyond its title. Only music sources
/// fill the first three, and only some videos have chapters.
fn parse_file_tags(node: &Value) -> FileTags {
    let text = |key: &str| {
        node.get(key)
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .map(str::to_string)
    };
    let artists = node
        .get("artists")
        .and_then(Value::as_array)
        .map(|names| names.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "))
        .filter(|names| !names.is_empty());

    FileTags {
        artist: artists.or_else(|| text("artist")),
        album: text("album"),
        track: text("track"),
        chapters: node
            .get("chapters")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|chapter| {
                let start_sec = chapter.get("start_time").and_then(Value::as_f64)?;
                let end_sec = chapter.get("end_time").and_then(Value::as_f64)?;
                let title = chapter.get("title").and_then(Value::as_str).unwrap_or_default().to_string();
                (end_sec > start_sec).then_some(Chapter { start_sec, end_sec, title })
            })
            .collect(),
    }
}

/// The subtitles a video offers, people's ahead of machines'. Where both exist
/// for a language the engine fetches the person's, so the machine's is no
/// choice at all. Live chat comes as a "language" of its own.
fn parse_subtitles(node: &Value) -> Vec<SubtitleTrack> {
    let languages = |key: &str| {
        let mut found = Vec::new();
        for (language, tracks) in node.get(key).and_then(Value::as_object).into_iter().flatten() {
            let Some(tracks) = tracks.as_array().filter(|tracks| !tracks.is_empty()) else {
                continue;
            };
            let code = !language.is_empty()
                && language.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-');
            if code && language != "live_chat" {
                let name = tracks.iter().find_map(|track| track.get("name")?.as_str());
                found.push((language.clone(), name.map(str::to_string)));
            }
        }
        found
    };

    let mut subtitles: Vec<SubtitleTrack> = languages("subtitles")
        .into_iter()
        .map(|(language, name)| SubtitleTrack { language, name, automatic: false, url: None })
        .collect();
    for (language, name) in languages("automatic_captions") {
        if !subtitles.iter().any(|track| track.language == language) {
            subtitles.push(SubtitleTrack { language, name, automatic: true, url: None });
        }
    }
    subtitles
}

/// The first line of a post's caption, for when it has no title of its own.
fn caption_line(node: &Value) -> Option<String> {
    node.get("description")
        .and_then(Value::as_str)
        .and_then(|text| text.lines().map(str::trim).find(|line| !line.is_empty()))
        .map(|line| {
            if line.chars().count() > 100 {
                format!("{}...", line.chars().take(97).collect::<String>().trim_end())
            } else {
                line.to_string()
            }
        })
}

/// Whether a result with no stream is a photo post.
///
/// Only the platforms that publish photo posts qualify. Anywhere else, a
/// thumbnail without a stream is the poster of a video that is protected, not
/// live yet or still processing, and offering that frame as "the photo" would
/// be a false answer. Even on these platforms a result that has a running
/// time, or is live, is a video that could not be read.
fn is_photo_post(node: &Value, platform: PlatformId) -> bool {
    let publishes_photos = matches!(platform, PlatformId::Instagram | PlatformId::Pinterest);
    let protected = node.get("_has_drm").and_then(Value::as_bool).unwrap_or(false);
    let live = node
        .get("live_status")
        .and_then(Value::as_str)
        .is_some_and(|status| status != "not_live");
    let timed = node
        .get("duration")
        .and_then(Value::as_f64)
        .is_some_and(|seconds| seconds > 0.0);
    publishes_photos && !protected && !live && !timed
}

/// A photo's engine-given name, corrected.
///
/// Where a source gives no title the engine names what it read a video: "Video
/// by someone" on Instagram, "Pinterest video #123" in general. For a photo
/// that is simply wrong.
fn photo_title(title: String, node: &Value, creator: Option<&str>) -> String {
    if let Some(account) = title.strip_prefix("Video by ") {
        return format!("Photo by {account}");
    }

    let id = node.get("id").and_then(Value::as_str).unwrap_or_default();
    if !id.is_empty() && title.ends_with(&format!(" video #{id}")) {
        return caption_line(node)
            .or_else(|| creator.map(|name| format!("Photo by {name}")))
            .unwrap_or_else(|| format!("Photo {id}"));
    }
    title
}

/// A size in an image address: `s1080x1080` or `p640x640` between separators.
/// CDNs serving several renditions of one picture name them this way.
static SIZE_IN_URL: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"[_/=.,-][sp](\d{2,5})x(\d{2,5})(?:[_/&.,?-]|$)").expect("size pattern is valid")
});

/// A crop box in an image address, e.g. `c0.0.1439.1439a`: a square cut of
/// the picture made for a grid, not the picture.
static CROP_IN_URL: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"[_/=,-]c\d+\.\d+\.\d+\.\d+a?[_/&.,-]").expect("crop pattern is valid")
});

struct ImageCandidate {
    url: String,
    width: Option<u32>,
    height: Option<u32>,
    headers: Vec<(String, String)>,
}

impl ImageCandidate {
    fn from_json(node: &Value) -> Option<Self> {
        let url = node
            .get("url")
            .and_then(Value::as_str)
            .filter(|url| url.starts_with("http"))?
            .to_string();
        let dimension = |key: &str| {
            node.get(key)
                .and_then(Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
                .filter(|value| *value > 0)
        };
        Some(Self {
            width: dimension("width"),
            height: dimension("height"),
            headers: string_pairs(node.get("http_headers")),
            url,
        })
    }

    /// Width and height: as stated, or else as the address names them -- for
    /// a CDN's bounded rendition, the box it fits in.
    fn size(&self) -> Option<(u64, u64)> {
        match (self.width, self.height) {
            (Some(width), Some(height)) => Some((u64::from(width), u64::from(height))),
            _ => SIZE_IN_URL.captures(&self.url).and_then(|size| {
                Some((size.get(1)?.as_str().parse().ok()?, size.get(2)?.as_str().parse().ok()?))
            }),
        }
    }

    /// Larger first, uncropped ahead of cropped. A rendition whose size is
    /// neither stated nor written into its address is the undecorated
    /// original, which is larger than any bounded rendition of it.
    fn rank(&self) -> (u64, bool) {
        let pixels = self.size().map_or(u64::MAX, |(width, height)| width * height);
        (pixels, !CROP_IN_URL.is_match(&self.url))
    }
}

/// The shorter side a picture in the pick-from grid needs: a tile is about
/// 135 points across on the desktop and 100 on a phone, drawn at two or three
/// device pixels to the point.
const GRID_SIDE: u64 = 300;

/// A small rendition of a photo, for the grid its post is picked from. The
/// engine previews a carousel photo with its original -- 926 KB measured on an
/// Instagram post, where the 320-pixel rendition listed beside it is 25 KB, and
/// the grid holds every one of them at once. `None` when no rendition says it
/// is at least that large; the item's own thumbnail stands in then.
fn grid_thumbnail(node: &Value) -> Option<String> {
    node.get("thumbnails")
        .and_then(Value::as_array)?
        .iter()
        .filter_map(ImageCandidate::from_json)
        .filter(|candidate| viewable(&candidate.url))
        .filter_map(|candidate| {
            let (width, height) = candidate.size()?;
            (width.min(height) >= GRID_SIDE).then_some((width * height, candidate.url))
        })
        .min_by_key(|(pixels, _)| *pixels)
        .map(|(_, url)| url)
}

/// The full-size photo out of the renditions the engine lists for a post.
fn best_image(node: &Value) -> Option<MediaFormat> {
    let mut candidates: Vec<ImageCandidate> = node
        .get("thumbnails")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(ImageCandidate::from_json)
        .collect();

    if let Some(url) = node
        .get("thumbnail")
        .and_then(Value::as_str)
        .filter(|url| url.starts_with("http"))
    {
        if !candidates.iter().any(|candidate| candidate.url == url) {
            candidates.push(ImageCandidate {
                url: url.to_string(),
                width: None,
                height: None,
                headers: Vec::new(),
            });
        }
    }

    let best = candidates.into_iter().max_by_key(ImageCandidate::rank)?;

    // Headers the post was read with (a Referer, usually), then any the
    // rendition itself asks for.
    let mut headers = string_pairs(node.get("http_headers"));
    for (name, value) in best.headers {
        headers.retain(|(existing, _)| !existing.eq_ignore_ascii_case(&name));
        headers.push((name, value));
    }

    Some(providers::image_format("image", best.url, best.width, best.height, headers))
}

fn string_pairs(value: Option<&Value>) -> Vec<(String, String)> {
    value
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(key, value)| value.as_str().map(|v| (key.clone(), v.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

/// What a format says about one of its two tracks.
///
/// yt-dlp writes the literal string "none" for a track a format does not
/// carry, and leaves the field out when the extractor could not tell. Those
/// are different answers. Reading the second as the first is what made every
/// X video arrive silent: X's progressive MP4s carry their sound but name no
/// codec, and its HLS sound rendition names no audio codec either, so the
/// files read as picture only and the sound as nothing at all.
enum Track {
    Named(String),
    Absent,
    Unknown,
}

impl Track {
    fn read(value: Option<&Value>) -> Self {
        match value.and_then(Value::as_str).map(str::trim) {
            Some("none") => Self::Absent,
            Some(codec) if !codec.is_empty() => Self::Named(codec.to_string()),
            _ => Self::Unknown,
        }
    }

    fn name(self) -> Option<String> {
        match self {
            Self::Named(codec) => Some(codec),
            _ => None,
        }
    }
}

fn parse_format(node: &Value) -> Option<MediaFormat> {
    let url = node.get("url").and_then(Value::as_str)?.to_string();
    if url.is_empty() {
        return None;
    }

    let id = node
        .get("format_id")
        .and_then(Value::as_str)
        .unwrap_or("default")
        .to_string();

    let protocol = node
        .get("protocol")
        .and_then(Value::as_str)
        .unwrap_or("https")
        .to_string();

    let video_track = Track::read(node.get("vcodec"));
    let audio_track = Track::read(node.get("acodec"));

    let width = node.get("width").and_then(Value::as_u64).map(|v| v as u32);
    let height = node.get("height").and_then(Value::as_u64).map(|v| v as u32);
    let container = node
        .get("ext")
        .and_then(Value::as_str)
        .unwrap_or("bin")
        .to_string();

    let mut has_video = match &video_track {
        Track::Named(_) => true,
        Track::Absent => false,
        Track::Unknown => height.is_some() && detect::is_video_extension(&container),
    };
    // An unnamed sound track is read the way yt-dlp reads it: present unless
    // the format says otherwise. A stream that states it has no picture is its
    // sound, and an unlabelled progressive video file carries its own.
    let mut has_audio = match &audio_track {
        Track::Named(_) => true,
        Track::Absent => false,
        Track::Unknown => match video_track {
            Track::Absent => !detect::is_image_extension(&container),
            _ => has_video,
        },
    };

    // Neither codec named and no size given is how the engine reports a bare
    // HLS media playlist -- the address a page's player actually fetches, and
    // so the one the browser extension hands over. Read as carrying nothing,
    // it left such a link with no stream at all. What it is delivered as says
    // what it holds: sound in a sound container, otherwise a stream or a video
    // file carries both.
    let unlabelled = matches!(video_track, Track::Unknown)
        && matches!(audio_track, Track::Unknown)
        && height.is_none();
    if unlabelled && detect::is_audio_extension(&container) {
        (has_video, has_audio) = (false, true);
    } else if unlabelled && (is_segmented(&protocol) || detect::is_video_extension(&container)) {
        (has_video, has_audio) = (true, true);
    }
    // A GIF never carries an audio stream.
    if container.eq_ignore_ascii_case("gif") {
        has_audio = false;
    }
    let is_image = !has_video && !has_audio && detect::is_image_extension(&container);
    let vcodec = video_track.name();
    let acodec = audio_track.name();

    let kind = if is_image {
        FormatKind::Image
    } else if has_video && has_audio {
        FormatKind::Muxed
    } else if has_video {
        FormatKind::Video
    } else if has_audio {
        FormatKind::Audio
    } else {
        return None;
    };

    let abr = node.get("abr").and_then(Value::as_f64);
    let tbr = node.get("tbr").and_then(Value::as_f64);

    let http_headers = string_pairs(node.get("http_headers"));

    let note = node
        .get("format_note")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(str::to_string);

    let quality_label = quality_label(kind, height, width, abr.or(tbr), note.as_deref());

    Some(MediaFormat {
        id,
        kind,
        container,
        // Segmented protocols need a real HLS/DASH client; a ranged GET cannot
        // fetch a manifest's worth of segments.
        needs_engine_download: is_segmented(&protocol),
        protocol,
        language: node
            .get("language")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|language| !language.is_empty() && *language != "und")
            .map(str::to_string),
        language_preference: node.get("language_preference").and_then(Value::as_i64),
        has_video,
        has_audio,
        width,
        height,
        fps: node.get("fps").and_then(Value::as_f64),
        vcodec,
        acodec,
        tbr,
        vbr: node.get("vbr").and_then(Value::as_f64),
        abr,
        filesize: node.get("filesize").and_then(Value::as_u64),
        filesize_approx: node.get("filesize_approx").and_then(Value::as_u64),
        quality_label,
        watermarked: None,
        note,
        url: Some(url),
        http_headers,
    })
}

/// Whether FFmpeg can be pointed at the middle of this stream.
///
/// Deliberately not [`is_segmented`], which asks a different question and
/// answers this one backwards: a plain progressive file on `https` is the best
/// case there is -- one ranged GET, and a ten-second cut out of a half-hour
/// video moves half a megabyte instead of twenty-eight. What cannot be seeked
/// into is the genuinely segmented and the genuinely live: `http_dash_segments`
/// hands out numbered pieces rather than a file, and `ism`, `rtmp` and the
/// websocket protocols have no addressable middle at all. HLS sits between the
/// two: only the covering segments come down, but the cut lands on a segment
/// edge unless it is re-encoded.
pub fn is_seekable(protocol: &str) -> bool {
    let protocol = protocol.trim().to_ascii_lowercase();
    if protocol.contains("dash_segments") || protocol.contains("ism") {
        return false;
    }
    if protocol.starts_with("rtmp") || protocol.starts_with("rtsp") || protocol.contains("websocket")
    {
        return false;
    }
    protocol == "https" || protocol == "http" || protocol.contains("m3u8")
}

/// Whether the editor may offer to fetch just a slice of this link.
///
/// This is the question the interface asks before the user has chosen a
/// quality, so it can only answer for the link as a whole: is there a timed
/// rendition here that FFmpeg could be pointed into the middle of. The strict
/// test -- that every stream the plan actually picks is seekable, because a
/// rendition whose picture and sound arrive separately is cut in one pass over
/// both and one unseekable half sinks it -- belongs to the fetch itself, which
/// knows which formats it chose. A live stream has no fixed timeline to cut
/// against, and a link with no duration has nothing to cut at all.
fn range_fetchable(formats: &[MediaFormat], is_live: bool, node: &Value) -> bool {
    if is_live {
        return false;
    }
    let duration = node.get("duration").and_then(Value::as_f64).unwrap_or(0.0);
    // A duration that is not a number is not a duration: a link reporting one
    // has nothing for a mark to be measured against.
    if !duration.is_finite() || duration <= 0.0 {
        return false;
    }
    let timed: Vec<&MediaFormat> = formats
        .iter()
        .filter(|format| format.kind != FormatKind::Image)
        .collect();
    !timed.is_empty() && timed.iter().any(|format| is_seekable(&format.protocol))
}

pub fn is_segmented(protocol: &str) -> bool {
    protocol.contains("m3u8")
        || protocol.contains("dash")
        || protocol.contains("ism")
        || protocol.contains("f4m")
        || protocol.starts_with("rtmp")
        || protocol.starts_with("rtsp")
        || protocol.contains("websocket")
}

fn quality_label(
    kind: FormatKind,
    height: Option<u32>,
    width: Option<u32>,
    bitrate: Option<f64>,
    note: Option<&str>,
) -> String {
    match kind {
        FormatKind::Audio => bitrate
            .filter(|value| *value > 0.0)
            .map(|value| format!("{} kbps", value.round() as u64))
            .or_else(|| note.map(str::to_string))
            .unwrap_or_else(|| "Audio".to_string()),
        FormatKind::Image => match (width, height) {
            (Some(w), Some(h)) => format!("{w}x{h}"),
            _ => "Image".to_string(),
        },
        _ => match (height, width) {
            (Some(h), _) if h > 0 => format!("{h}p"),
            (_, Some(w)) if w > 0 => format!("{w}w"),
            _ => note.unwrap_or("Video").to_string(),
        },
    }
}

/// Whether the webview can show a picture at this address: it cannot show
/// HEIC, which is what some sources keep a photo's original in.
fn viewable(url: &str) -> bool {
    url.starts_with("http")
        && !detect::classify(url)
            .and_then(|info| info.direct_extension)
            .is_some_and(|extension| extension == "heic" || extension == "heif")
}

fn pick_thumbnail(node: &Value) -> Option<String> {
    // Where the original is one the webview cannot show, a smaller JPEG of it
    // previews instead.
    if let Some(url) = node.get("thumbnail").and_then(Value::as_str).filter(|url| viewable(url)) {
        return Some(url.to_string());
    }

    // Otherwise take the widest thumbnail the source offers, which is the one
    // that will still look sharp in the preview card.
    node.get("thumbnails")
        .and_then(Value::as_array)?
        .iter()
        .filter(|entry| entry.get("url").and_then(Value::as_str).is_some_and(viewable))
        .max_by_key(|entry| entry.get("width").and_then(Value::as_u64).unwrap_or(0))
        .and_then(|entry| entry.get("url").and_then(Value::as_str))
        .map(str::to_string)
}

fn infer_media_kind(formats: &[MediaFormat], node: &Value) -> MediaKind {
    if formats.iter().any(|f| f.has_video) {
        MediaKind::Video
    } else if formats.iter().any(|f| f.kind == FormatKind::Image) {
        MediaKind::Image
    } else if formats.iter().any(|f| f.has_audio) {
        MediaKind::Audio
    } else if node.get("duration").and_then(Value::as_f64).is_some() {
        MediaKind::Video
    } else {
        MediaKind::Image
    }
}

/// Mark which formats carry a platform watermark.
///
/// This only reports what the source itself distinguishes -- TikTok publishes a
/// watermarked rendition alongside clean ones, and yt-dlp labels them. Nothing
/// here removes a watermark; when a platform only offers a stamped rendition,
/// that is reported as `WatermarkedOnly` and the UI says so.
fn apply_watermark_flags(
    platform: PlatformId,
    formats: &mut [MediaFormat],
) -> (WatermarkSupport, usize) {
    if platform != PlatformId::Tiktok {
        return (WatermarkSupport::NotApplicable, 0);
    }

    let mut clean = 0usize;
    let mut stamped = 0usize;

    for format in formats.iter_mut() {
        if !format.has_video {
            continue;
        }
        let id = format.id.to_ascii_lowercase();
        let note = format.note.as_deref().unwrap_or("").to_ascii_lowercase();

        let is_watermarked = note.contains("watermark")
            || id.starts_with("download")
            || id.contains("watermark");

        format.watermarked = Some(is_watermarked);
        if is_watermarked {
            stamped += 1;
        } else {
            clean += 1;
        }
    }

    let support = if clean > 0 {
        WatermarkSupport::CleanAvailable
    } else if stamped > 0 {
        WatermarkSupport::WatermarkedOnly
    } else {
        WatermarkSupport::NotApplicable
    };

    (support, clean)
}

/// Best first, so the default selection is a simple "take the head".
fn sort_formats(formats: &mut [MediaFormat]) {
    formats.sort_by(|a, b| {
        b.pixels()
            .cmp(&a.pixels())
            .then_with(|| {
                b.tbr
                    .unwrap_or(0.0)
                    .partial_cmp(&a.tbr.unwrap_or(0.0))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| {
                b.abr
                    .unwrap_or(0.0)
                    .partial_cmp(&a.abr.unwrap_or(0.0))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            // Prefer a stream we can fetch ourselves over one that needs the
            // engine, all else being equal.
            .then_with(|| a.needs_engine_download.cmp(&b.needs_engine_download))
    });
}

/// Where the engine should write when it handles a download itself.
pub fn output_template(target: &Path) -> String {
    target.to_string_lossy().into_owned()
}

pub fn log_engine_invocation(args: &[String]) {
    log_debug!(
        "engine",
        "invoking with {} args: {:?}",
        args.len(),
        logging::redact_args(args)
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format_json(id: &str, note: Option<&str>) -> Value {
        serde_json::json!({
            "format_id": id,
            "url": "https://cdn.test/v.mp4",
            "ext": "mp4",
            "vcodec": "h264",
            "acodec": "aac",
            "height": 1080,
            "width": 1920,
            "format_note": note,
        })
    }

    #[test]
    fn classifies_unsupported_urls() {
        let err = classify_engine_error("ERROR: Unsupported URL: https://example.test/");
        assert_eq!(err.code(), "unsupported");
    }

    #[test]
    fn classifies_private_media_as_forbidden() {
        let err = classify_engine_error("ERROR: This video is private");
        assert_eq!(err.code(), "forbidden");
    }

    #[test]
    fn classifies_missing_media_as_not_found() {
        assert_eq!(
            classify_engine_error("ERROR: HTTP Error 404: Not Found").code(),
            "notFound"
        );
        assert_eq!(
            classify_engine_error("ERROR: Video unavailable").code(),
            "notFound"
        );
    }

    #[test]
    fn a_login_wall_is_forbidden_however_the_engine_words_it() {
        let messages = [
            "ERROR: [vimeo] 76979871: The web client only works when logged-in.              Use --cookies, --cookies-from-browser, --username and --password to              provide account credentials",
            "ERROR: Sign in to confirm your age",
            "ERROR: This video is available to Music Premium members",
            "ERROR: Please log in to view this content",
            "ERROR: Login required",
            "ERROR: HTTP Error 401: Unauthorized",
            "ERROR: HTTP Error 429: Too Many Requests",
        ];
        for message in messages {
            assert_eq!(
                classify_engine_error(message).code(),
                "forbidden",
                "misclassified: {message}"
            );
        }
    }

    #[test]
    fn a_region_refusal_is_told_apart_from_a_sign_in_wall() {
        let messages = [
            "ERROR: This video is not available in your country",
            "ERROR: [TikTok] 7690222358904196374: Video not available, status code 10231; please report this issue on  https://github.com/yt-dlp/yt-dlp/issues?q= , filling out the appropriate issue template. Confirm you are on the latest version using  yt-dlp -U",
            "ERROR: [youtube] AbCdEf12345: The uploader has not made this video available in your country",
        ];
        for message in messages {
            let err = classify_engine_error(message);
            assert_eq!(err.code(), "regionBlocked", "misclassified: {message}");
            assert!(!err.retryable(), "no retry changes a region refusal");
        }
    }

    #[test]
    fn a_membership_wall_is_told_apart_from_every_other_refusal() {
        // As YouTube words it, passed through by the engine: the plain case,
        // the tiered case, and a members-only live stream.
        let walls = [
            "ERROR: [youtube] AbCdEf12345: Join this channel to get access to members-only content like this video, and other exclusive perks.",
            "ERROR: [youtube] AbCdEf12345: This video is available to this channel's members on level: Supporters (or any higher level). Join this channel to get access to members-only content and other exclusive perks.",
            "ERROR: [youtube] AbCdEf12345: This live stream is members-only content",
        ];
        for wall in walls {
            let err = classify_engine_error(wall);
            assert_eq!(err.code(), "membershipRequired", "misclassified: {wall}");
        }
    }

    #[test]
    fn a_bot_check_is_never_blamed_on_the_membership() {
        // The worst message this feature could produce: the user connects a
        // browser, the download still fails, and the app says the membership
        // is the problem. A bot check is its own wall and stays one.
        let checks = [
            "ERROR: [youtube] AbCdEf12345: Sign in to confirm you're not a bot. Use --cookies-from-browser or --cookies for the authentication.",
            "ERROR: [youtube] AbCdEf12345: Sign in to confirm you\u{2019}re not a bot",
            "ERROR: [youtube] AbCdEf12345: Some formats are missing a GVS PO Token",
        ];
        for check in checks {
            assert_eq!(classify_engine_error(check).code(), "forbidden", "{check}");
        }

        // Even when a stale members-only warning is still on the buffer above
        // the refusal that actually stopped the run.
        let both = "WARNING: [youtube] AbCdEf12345: members-only content\n\
                    ERROR: [youtube] AbCdEf12345: Sign in to confirm you're not a bot";
        assert_eq!(classify_engine_error(both).code(), "forbidden");
    }

    #[test]
    fn a_paid_tier_that_is_not_a_channel_membership_stays_a_plain_refusal() {
        // Music Premium is not something a linked browser is asked to answer
        // differently, so it must not borrow the membership message.
        assert_eq!(
            classify_engine_error("ERROR: This video is available to Music Premium members").code(),
            "forbidden"
        );
    }

    #[test]
    fn a_session_is_only_offered_for_a_wall_on_a_host_the_link_serves() {
        let settings = Settings::default();

        let membership = AppError::MembershipRequired { detail: "x".into() };
        let missing = AppError::NotFound { status: 404, detail: "x".into() };

        // Nothing but a refusal, and nothing off the hosts the link serves,
        // ever reaches the point of asking for a lease at all. Every case here
        // is turned away before one, which is what keeps this test off the
        // developer's own stored sessions.
        assert!(session_for(&missing, "https://www.youtube.com/watch?v=abc", &settings).is_none());
        assert!(session_for(&membership, "https://vimeo.com/76979871", &settings).is_none());

        // TikTok's wall is no reason to lend anything to another site, and a
        // refusal TikTok gives everyone is no reason to lend TikTok's.
        let tiktok_wall = AppError::TiktokSignIn {
            detail: "x".into(),
            session_tried: false,
        };
        let forbidden = AppError::Forbidden {
            status: 403,
            detail: "x".into(),
        };
        assert!(session_for(&tiktok_wall, "https://vimeo.com/76979871", &settings).is_none());
        assert!(session_for(&forbidden, "https://www.tiktok.com/@a/video/1", &settings).is_none());
    }

    /// Verbatim from yt-dlp 2026.08.19, given the app's own arguments, on the
    /// age-restricted post that started this.
    const TIKTOK_AUDIENCE_WALL: &str = "ERROR: [TikTok] 7670756126907960589: This post may not be comfortable for some audiences. Log in for access. Use --cookies-from-browser or --cookies for the authentication. See  https://github.com/yt-dlp/yt-dlp/wiki/FAQ#how-do-i-pass-cookies-to-yt-dlp  for how to manually pass cookies";

    #[test]
    fn a_tiktok_audience_wall_asks_for_a_tiktok_sign_in() {
        let err = classify_engine_error(TIKTOK_AUDIENCE_WALL);
        assert_eq!(err.code(), "tiktokSignIn");
        // The desktop's browser can answer it; a phone has nothing to lend.
        assert_eq!(err.retryable(), cfg!(windows));
        assert!(
            err.technical()
                .is_some_and(|text| text.contains("comfortable for some audiences")),
            "{:?}",
            err.technical()
        );
    }

    #[test]
    fn every_tiktok_sign_in_wall_is_recognised() {
        for wall in [
            "ERROR: [TikTok] 1: You do not have permission to view this post. Log into an account that has access. Use --cookies-from-browser or --cookies for the authentication. See  https://github.com/yt-dlp/yt-dlp/wiki/FAQ#how-do-i-pass-cookies-to-yt-dlp  for how to manually pass cookies",
            "ERROR: [TikTok] 1: TikTok is requiring login for access to this content. Use --cookies-from-browser or --cookies for the authentication.",
            "ERROR: [tiktok:user] x: This user's account is private. Log into an account that has access",
        ] {
            assert_eq!(classify_engine_error(wall).code(), "tiktokSignIn", "{wall}");
        }
    }

    #[test]
    fn a_tiktok_refusal_no_sign_in_answers_stays_what_it_was() {
        let blocked = classify_engine_error(
            "ERROR: [TikTok] 1: Your IP address is blocked from accessing this post",
        );
        assert_ne!(blocked.code(), "tiktokSignIn");
        assert_eq!(
            classify_engine_error(
                "ERROR: [TikTok] 1: Unable to download webpage: HTTP Error 403: Forbidden"
            )
            .code(),
            "forbidden"
        );
        // Another site's words for the same thing are that site's refusal.
        assert_eq!(
            classify_engine_error("ERROR: [twitter] 1: Log in for access").code(),
            "forbidden"
        );
    }

    #[test]
    fn a_cookie_value_never_reaches_the_error_card() {
        let stderr = "ERROR: [youtube] abc: Unable to load cookies: SID=g.a000SESSIONVALUE9f";
        let detail = classify_engine_error(stderr).technical().unwrap();
        assert!(!detail.contains("g.a000SESSIONVALUE9f"), "{detail}");
    }

    #[test]
    fn a_login_wall_is_not_reported_as_retryable_nonsense() {
        let err = classify_engine_error("ERROR: The web client only works when logged-in.");
        // Retrying an auth wall is pointless but harmless; what matters is that
        // the user is told the real reason rather than "something went wrong".
        assert_eq!(err.code(), "forbidden");
        assert!(err.technical().is_some_and(|t| t.contains("logged-in")));
    }

    #[test]
    fn a_partial_fetch_without_ffmpeg_asks_for_ffmpeg() {
        // Verbatim from this engine, 2026.08.19, asked for a range with
        // `--ffmpeg-location` pointing at a directory that holds none.
        let err = classify_engine_error(
            "ERROR: You have requested downloading the video partially, but ffmpeg is not installed. Aborting",
        );
        assert_eq!(err.code(), "ffmpegMissing");
        // The word "installed" sits inside the broad refusal check below this
        // one; landing there would offer to try again for something that will
        // never work until a tool is installed.
        assert!(!err.retryable());
    }

    #[test]
    fn classifies_connection_problems_as_network() {
        let err = classify_engine_error("ERROR: Unable to download webpage: getaddrinfo failed");
        assert_eq!(err.code(), "network");
        assert!(err.retryable());
    }

    #[test]
    fn a_failed_lookup_is_a_network_error_whatever_the_id_spells() {
        // As reported from a phone whose DNS gave no answer, and the same
        // with the backup lookup's reason and an id that contains "geo".
        let reported = "ERROR: [vm.tiktok] ZSq4hQv5y: Unable to download webpage: [Errno 7] No address associated with hostname (caused by TransportError('[Errno 7] No address associated with hostname'))";
        let with_backup = "ERROR: [vm.tiktok] ZSgeo4Qv5: Unable to download webpage: [Errno 7] No address associated with hostname; backup lookup: 1.1.1.1 timed out, 8.8.8.8 timed out (caused by TransportError('...'))";

        for stderr in [reported, with_backup] {
            let err = classify_engine_error(stderr);
            assert_eq!(err.code(), "network", "misclassified: {stderr}");
            assert!(err.retryable());
            assert!(err.technical().is_some_and(|detail| detail.contains("No address associated with hostname")));
        }
    }

    /// The engine has to be told what a runtime is, not only where it is, and
    /// a pair it does not recognise is one it silently ignores.
    #[test]
    #[cfg(not(target_os = "android"))]
    fn a_runtime_is_named_after_the_program_it_points_at() {
        assert_eq!(
            runtime_spec(Path::new(r"C:\Users\x\AppData\Roaming\UniversalDownloader\tools\js\deno.exe")),
            Some(r"deno:C:\Users\x\AppData\Roaming\UniversalDownloader\tools\js\deno.exe".to_string())
        );
        assert_eq!(
            runtime_spec(Path::new(r"C:\Program Files\nodejs\node.exe")),
            Some(r"node:C:\Program Files\nodejs\node.exe".to_string())
        );
    }

    #[test]
    fn segmented_protocols_are_delegated_to_the_engine() {
        assert!(is_segmented("m3u8_native"));
        assert!(is_segmented("http_dash_segments"));
        assert!(!is_segmented("https"));
        assert!(!is_segmented("http"));
    }

    #[test]
    fn tiktok_watermarked_formats_are_flagged_and_clean_ones_offered() {
        let mut formats: Vec<MediaFormat> = [
            format_json("download_addr-0", None),
            format_json("play_addr-1", None),
        ]
        .iter()
        .filter_map(parse_format)
        .collect();

        let (support, clean) = apply_watermark_flags(PlatformId::Tiktok, &mut formats);
        assert_eq!(support, WatermarkSupport::CleanAvailable);
        assert_eq!(clean, 1);
        assert_eq!(formats[0].watermarked, Some(true));
        assert_eq!(formats[1].watermarked, Some(false));
    }

    #[test]
    fn tiktok_with_only_stamped_formats_reports_watermarked_only() {
        let mut formats: Vec<MediaFormat> = [format_json("download_addr-0", Some("watermarked"))]
            .iter()
            .filter_map(parse_format)
            .collect();
        let (support, clean) = apply_watermark_flags(PlatformId::Tiktok, &mut formats);
        assert_eq!(support, WatermarkSupport::WatermarkedOnly);
        assert_eq!(clean, 0);
    }

    #[test]
    fn other_platforms_report_watermarking_as_not_applicable() {
        let mut formats: Vec<MediaFormat> =
            [format_json("137", None)].iter().filter_map(parse_format).collect();
        let (support, _) = apply_watermark_flags(PlatformId::Youtube, &mut formats);
        assert_eq!(support, WatermarkSupport::NotApplicable);
        assert_eq!(formats[0].watermarked, None);
    }

    #[test]
    fn a_video_only_stream_is_not_marked_as_muxed() {
        let node = serde_json::json!({
            "format_id": "137",
            "url": "https://cdn.test/v.mp4",
            "ext": "mp4",
            "vcodec": "avc1.640028",
            "acodec": "none",
            "height": 1080,
        });
        let format = parse_format(&node).unwrap();
        assert_eq!(format.kind, FormatKind::Video);
        assert!(format.has_video && !format.has_audio);
        assert_eq!(format.quality_label, "1080p");
    }

    #[test]
    fn an_audio_stream_is_labelled_by_bitrate() {
        let node = serde_json::json!({
            "format_id": "140",
            "url": "https://cdn.test/a.m4a",
            "ext": "m4a",
            "vcodec": "none",
            "acodec": "mp4a.40.2",
            "abr": 192.0,
        });
        let format = parse_format(&node).unwrap();
        assert_eq!(format.kind, FormatKind::Audio);
        assert_eq!(format.quality_label, "192 kbps");
    }

    /// An X video as the engine lists it (2026.08.19): progressive MP4s that
    /// name neither codec, HLS picture renditions that say they have no sound,
    /// and HLS sound renditions that say they have no picture and nothing more.
    fn x_video() -> Value {
        let hls = |id: &str, codec: &str, width: u32, height: u32, tbr: f64| {
            serde_json::json!({
                "format_id": id, "url": format!("https://video.twimg.test/{id}.m3u8"),
                "protocol": "m3u8_native", "ext": "mp4",
                "vcodec": codec, "acodec": "none", "width": width, "height": height, "tbr": tbr,
            })
        };
        let http = |tbr: u32, width: u32, height: u32| {
            serde_json::json!({
                "format_id": format!("http-{tbr}"), "url": format!("https://video.twimg.test/{tbr}.mp4"),
                "protocol": "https", "ext": "mp4", "width": width, "height": height, "tbr": tbr,
            })
        };
        serde_json::json!({
            "id": "910031516746514432",
            "title": "A post",
            "duration": 47.48,
            "formats": [
                { "format_id": "hls-audio-128000-Audio", "url": "https://video.twimg.test/a.m3u8",
                  "protocol": "m3u8_native", "ext": "mp4", "vcodec": "none", "tbr": 128 },
                http(832, 640, 360),
                hls("hls-473", "avc1.42C01E", 640, 360, 473.6),
                http(2176, 1280, 720),
                hls("hls-1296", "avc1.4D401F", 1280, 720, 1296.3),
            ],
        })
    }

    #[test]
    fn an_x_video_keeps_its_sound() {
        let meta = parse_metadata(&x_video(), "https://x.com/a/status/910031516746514432").unwrap();
        let kind = |id: &str| meta.formats.iter().find(|format| format.id == id).map(|format| format.kind);

        assert_eq!(kind("http-2176"), Some(FormatKind::Muxed));
        assert_eq!(kind("hls-1296"), Some(FormatKind::Video));
        assert_eq!(kind("hls-audio-128000-Audio"), Some(FormatKind::Audio));

        for quality in [
            crate::model::QualityPreference::Auto,
            crate::model::QualityPreference::Best,
        ] {
            let plan = crate::downloader::plan::build(
                &meta,
                crate::model::DownloadMode::Video,
                quality,
                None,
                None,
                None,
                crate::model::WatermarkPreference::Any,
            )
            .unwrap();
            let video = plan.video.as_ref().unwrap();
            assert!(
                video.has_audio || plan.audio.is_some(),
                "{quality:?} chose {} with no sound",
                video.id
            );
            assert_eq!(video.height, Some(720));
        }
    }

    /// A TikTok video as the engine lists it (2026.08.19, probed 2026-10-08):
    /// the H.265 renditions state outright that they have no sound, the H.264
    /// 720p rendition carries the only clean sound, and nothing is offered as
    /// sound alone. Each clean rendition is listed once per CDN.
    fn tiktok_video() -> Value {
        let hevc = |id: &str, side: u32, kbps: u32, size: u64| {
            serde_json::json!({
                "format_id": id, "url": format!("https://v16-webapp-prime.tiktok.test/{id}"),
                "protocol": "https", "ext": "mp4", "vcodec": "h265", "acodec": "none",
                "width": side, "height": side, "tbr": kbps, "vbr": kbps, "abr": 0,
                "filesize": size, "quality": 1,
            })
        };
        let h264 = |id: &str| {
            serde_json::json!({
                "format_id": id, "url": format!("https://v16-webapp-prime.tiktok.test/{id}"),
                "protocol": "https", "ext": "mp4", "vcodec": "h264", "acodec": "aac",
                "width": 720, "height": 720, "tbr": 1207, "filesize": 37_655_063u64, "quality": 2,
            })
        };
        serde_json::json!({
            "id": "7691247381555268877",
            "title": "#montypythonandtheholygrail #lifeofbrian #fyp #movie #funny",
            "uploader": "edat673243",
            "duration": 249,
            "formats": [
                { "format_id": "download", "url": "https://v16-webapp-prime.tiktok.test/download",
                  "protocol": "https", "ext": "mp4", "vcodec": "h264", "acodec": "aac",
                  "format_note": "watermarked", "preference": -2 },
                hevc("bytevc1_540p_499667-0", 576, 499, 12_860_076),
                hevc("bytevc1_540p_499667-1", 576, 499, 12_860_076),
                h264("h264_720p_1207492-0"),
                h264("h264_720p_1207492-1"),
                hevc("bytevc1_720p_808614-0", 720, 808, 20_393_089),
                hevc("bytevc1_720p_808614-1", 720, 808, 20_393_089),
                hevc("bytevc1_1080p_1511769-0", 1080, 1511, 36_463_968),
                hevc("bytevc1_1080p_1511769-1", 1080, 1511, 36_463_968),
            ],
        })
    }

    #[test]
    fn a_tiktok_video_keeps_its_sound_when_its_sharpest_picture_has_none() {
        let meta = parse_metadata(
            &tiktok_video(),
            "https://www.tiktok.com/@edat673243/video/7691247381555268877",
        )
        .unwrap();
        let find = |id: &str| meta.formats.iter().find(|format| format.id == id).unwrap();
        assert_eq!(find("bytevc1_1080p_1511769-0").kind, FormatKind::Video);
        assert_eq!(find("h264_720p_1207492-0").kind, FormatKind::Muxed);
        assert_eq!(find("download").watermarked, Some(true));
        assert!(!meta.formats.iter().any(|format| format.kind == FormatKind::Audio));

        for quality in [
            crate::model::QualityPreference::Auto,
            crate::model::QualityPreference::Best,
            crate::model::QualityPreference::MaxHeight { height: 1080 },
        ] {
            for watermark in [crate::model::WatermarkPreference::Any, crate::model::WatermarkPreference::CleanOnly] {
                let plan = crate::downloader::plan::build(
                    &meta,
                    crate::model::DownloadMode::Video,
                    quality,
                    None,
                    None,
                    None,
                    watermark,
                )
                .unwrap();
                let video = plan.video.as_ref().unwrap();
                assert!(
                    video.has_audio || plan.audio.is_some(),
                    "{quality:?}/{watermark:?} chose {} with no sound",
                    video.id
                );
                if !matches!(quality, crate::model::QualityPreference::Auto) {
                    assert_eq!(video.height, Some(1080), "{quality:?}");
                    assert_eq!(plan.audio.as_ref().unwrap().id, "h264_720p_1207492-1");
                }
            }
        }
    }

    #[test]
    fn a_track_the_engine_could_not_name_is_not_a_track_it_denied() {
        // Only the audio stream of a direct link: the engine states there is
        // no picture and cannot tell the codec.
        let audio = serde_json::json!({ "format_id": "mp3", "url": "https://cdn.test/a.mp3", "ext": "mp3", "vcodec": "none" });
        assert_eq!(parse_format(&audio).unwrap().kind, FormatKind::Audio);

        // Stated absences still hold, and a picture stays a picture.
        let silent = serde_json::json!({ "format_id": "v", "url": "https://cdn.test/v.mp4", "ext": "mp4", "height": 720, "acodec": "none" });
        assert_eq!(parse_format(&silent).unwrap().kind, FormatKind::Video);
        let picture = serde_json::json!({ "format_id": "p", "url": "https://cdn.test/p.jpg", "ext": "jpg", "vcodec": "none" });
        assert_eq!(parse_format(&picture).unwrap().kind, FormatKind::Image);
        let storyboard = serde_json::json!({ "format_id": "sb0", "url": "https://cdn.test/sb", "ext": "mhtml", "vcodec": "none", "acodec": "none" });
        assert!(parse_format(&storyboard).is_none());
    }

    #[test]
    fn formats_without_a_url_are_dropped() {
        assert!(parse_format(&serde_json::json!({ "format_id": "x" })).is_none());
    }

    #[test]
    fn parses_a_minimal_payload_end_to_end() {
        let node = serde_json::json!({
            "title": "Example",
            "uploader": "someone",
            "duration": 42.0,
            "webpage_url": "https://www.youtube.com/watch?v=abc",
            "thumbnails": [
                { "url": "https://cdn.test/small.jpg", "width": 120 },
                { "url": "https://cdn.test/large.jpg", "width": 1280 }
            ],
            "formats": [format_json("18", None)],
        });
        let meta = parse_metadata(&node, "https://www.youtube.com/watch?v=abc").unwrap();
        assert_eq!(meta.title, "Example");
        assert_eq!(meta.creator.as_deref(), Some("someone"));
        assert_eq!(meta.platform, PlatformId::Youtube);
        assert_eq!(meta.media_kind, MediaKind::Video);
        assert_eq!(meta.thumbnail_url.as_deref(), Some("https://cdn.test/large.jpg"));
        assert_eq!(meta.formats.len(), 1);
    }

    #[test]
    fn a_payload_with_no_usable_stream_is_unsupported() {
        let node = serde_json::json!({ "title": "Example", "formats": [] });
        let err = parse_metadata(&node, "https://example.test/x").unwrap_err();
        assert_eq!(err.code(), "unsupported");
    }

    /// Renditions of one Instagram photo as the engine lists them: square
    /// crops and bounded sizes, and the undecorated original.
    fn instagram_renditions(file: &str) -> Value {
        let base = format!("https://scontent.cdninstagram.test/v/t51.82787-15/{file}_n.jpg");
        serde_json::json!([
            { "url": format!("{base}?stp=c0.0.1439.1439a_dst-jpg_e35_s1080x1080_tt6&oh=1") },
            { "url": format!("{base}?stp=c0.0.1439.1439a_dst-jpg_e35_s150x150_tt6&oh=1") },
            { "url": format!("{base}?stp=dst-jpg_e35_s1080x1080_tt6&oh=1") },
            { "url": format!("{base}?stp=dst-jpg_e35_s640x640_sh2.08_tt6&oh=1") },
            { "url": format!("{base}?stp=dst-jpg_e35_tt6&oh=1") },
            { "url": format!("{base}?stp=c0.0.1439.1439a_dst-jpg_e35_tt6&oh=1") },
        ])
    }

    fn instagram_photo(id: &str, file: &str) -> Value {
        serde_json::json!({
            "id": id,
            "title": "Video by someone",
            "description": "A caption\n#tags",
            "channel": "someone",
            "uploader": "Some One",
            "formats": [],
            "thumbnails": instagram_renditions(file),
            "thumbnail": format!("https://scontent.cdninstagram.test/v/t51.82787-15/{file}_n.jpg?stp=dst-jpg_e35_tt6&oh=1"),
            "http_headers": { "Referer": "https://www.instagram.com/" },
            "webpage_url": "https://www.instagram.com/p/POST/",
        })
    }

    #[test]
    fn an_instagram_photo_is_offered_at_full_size() {
        let meta = parse_result(
            &instagram_photo("BsOGulcndj-", "625727639"),
            "https://www.instagram.com/p/BsOGulcndj-/",
        )
        .unwrap();

        assert_eq!(meta.media_kind, MediaKind::Image);
        assert_eq!(meta.title, "Photo by someone");
        assert_eq!(meta.formats.len(), 1);

        let photo = &meta.formats[0];
        assert_eq!(photo.kind, FormatKind::Image);
        assert_eq!(photo.container, "jpg");
        assert!(
            photo.url.as_deref().unwrap().contains("stp=dst-jpg_e35_tt6"),
            "picked {:?} instead of the uncropped original",
            photo.url
        );
        assert!(photo
            .http_headers
            .iter()
            .any(|(name, value)| name == "Referer" && value == "https://www.instagram.com/"));
    }

    /// A playlist as the flat listing prints it, removed video included.
    fn flat_playlist() -> Value {
        serde_json::json!({
            "_type": "playlist",
            "id": "PLBCF2DAC6FFB574DE",
            "title": "Google Search Stories",
            "channel": "Google Search Stories",
            "uploader": "Google Search Stories",
            "playlist_count": 13,
            "webpage_url": "https://www.youtube.com/playlist?list=PLBCF2DAC6FFB574DE",
            "entries": [
                { "_type": "url", "ie_key": "Youtube", "id": "GvgqDSnpRQM",
                  "url": "https://www.youtube.com/watch?v=GvgqDSnpRQM",
                  "title": "Andrew Willis, Skatepark Engineer", "duration": 90,
                  "channel": "Google Search Stories",
                  "thumbnails": [{ "url": "https://i.ytimg.com/vi/GvgqDSnpRQM/hq720.jpg", "width": 720 }] },
                { "_type": "url", "ie_key": "Youtube", "id": "fIc_VEQ7Vo0",
                  "url": "https://www.youtube.com/watch?v=fIc_VEQ7Vo0", "title": null, "duration": null },
                { "_type": "url", "ie_key": "Youtube", "id": "V4DDt30Aat4",
                  "url": "https://www.youtube.com/watch?v=V4DDt30Aat4",
                  "title": "Mark Lesek: A New/Old Prosthetic", "duration": 159 },
                { "_type": "url", "ie_key": "Youtube", "id": "x1", "title": "[Private video]",
                  "url": "https://www.youtube.com/watch?v=x1" },
            ],
        })
    }

    #[test]
    fn a_playlist_is_listed_as_links_and_read_no_further() {
        let list = parse_result(&flat_playlist(), "https://www.youtube.com/playlist?list=PLBCF2DAC6FFB574DE").unwrap();
        assert!(list.listing);
        assert!(list.formats.is_empty());
        assert_eq!(list.title, "Google Search Stories");
        assert_eq!(list.media_kind, MediaKind::Gallery);
        assert_eq!(list.entry_count, Some(2), "what can be had, not what the source counts");
        assert_eq!(list.thumbnail_url.as_deref(), Some("https://i.ytimg.com/vi/GvgqDSnpRQM/hq720.jpg"));

        // The two the listing cannot name are gone, and the numbering closes up.
        let rows: Vec<_> = list.tracks.iter().map(|row| (row.position, row.title.as_str())).collect();
        assert_eq!(rows, [(1, "Andrew Willis, Skatepark Engineer"), (2, "Mark Lesek: A New/Old Prosthetic")]);
        assert_eq!(list.tracks[0].artists, "Google Search Stories");
        assert_eq!(list.tracks[0].duration_sec, Some(90.0));
        assert_eq!(list.entries[1].canonical_url, "https://www.youtube.com/watch?v=V4DDt30Aat4");
        assert!(list.items.is_empty());
    }

    #[test]
    fn a_listing_with_no_titles_names_its_rows_from_their_addresses() {
        let set = serde_json::json!({
            "_type": "playlist",
            "title": "Soulhack",
            "uploader": "Forss",
            "entries": [
                { "_type": "url_transparent", "ie_key": "Soundcloud", "id": "290",
                  "url": "https://soundcloud.com/forss/city-ports" },
            ],
        });
        let list = parse_result(&set, "https://soundcloud.com/forss/sets/soulhack").unwrap();
        assert_eq!(list.tracks[0].title, "city ports");
        assert_eq!(list.creator.as_deref(), Some("Forss"));
        assert_eq!(list.canonical_url, "https://soundcloud.com/forss/sets/soulhack");
        assert_eq!(list.entry_count, Some(1));
    }

    #[test]
    fn a_list_longer_than_the_limit_says_how_long_it_really_is() {
        let rows: Vec<Value> = (0..LIST_LIMIT)
            .map(|index| serde_json::json!({
                "_type": "url", "title": format!("Video {index}"),
                "url": format!("https://www.youtube.com/watch?v={index}"),
            }))
            .collect();
        let channel = serde_json::json!({ "_type": "playlist", "title": "Big", "playlist_count": 4200, "entries": rows });
        let list = parse_result(&channel, "https://www.youtube.com/@big/videos").unwrap();
        assert_eq!(list.tracks.len(), LIST_LIMIT as usize);
        assert_eq!(list.entry_count, Some(4200));
    }

    #[test]
    fn a_list_with_nothing_left_to_list_says_so() {
        let empty = serde_json::json!({
            "_type": "playlist",
            "entries": [{ "_type": "url", "url": "https://www.youtube.com/watch?v=gone", "title": null }],
        });
        let err = parse_result(&empty, "https://www.youtube.com/playlist?list=PLx").unwrap_err();
        assert_eq!(err.code(), "unsupported");
    }

    #[test]
    fn a_channel_front_page_points_at_its_first_tab() {
        let channel = serde_json::json!({
            "_type": "playlist",
            "title": "YouTube",
            "entries": [
                { "_type": "playlist", "title": "YouTube - Videos", "webpage_url": "https://www.youtube.com/@YouTube/videos" },
                { "_type": "playlist", "title": "YouTube - Shorts", "webpage_url": "https://www.youtube.com/@YouTube/shorts" },
            ],
        });
        let found = parse_result(&channel, "https://www.youtube.com/@YouTube").unwrap();
        assert!(found.listing);
        assert!(found.tracks.is_empty());
        assert_eq!(found.list_url.as_deref(), Some("https://www.youtube.com/@YouTube/videos"));
    }

    #[test]
    fn a_video_keeps_the_list_its_link_names_and_a_post_stays_a_gallery() {
        let video = serde_json::json!({
            "title": "One video",
            "formats": [{ "format_id": "18", "url": "https://cdn.test/v.mp4", "ext": "mp4",
                          "vcodec": "avc1", "acodec": "mp4a", "height": 360 }],
        });
        let one = parse_result(&video, "https://www.youtube.com/watch?v=a&list=PLabc").unwrap();
        assert!(!one.listing);
        assert_eq!(one.list_url.as_deref(), Some("https://www.youtube.com/playlist?list=PLabc"));

        // Items that arrive whole are no listing, flat or not.
        let post = parse_result(&carousel(), "https://www.instagram.com/p/DQ3zR6-DPGm/").unwrap();
        assert!(!post.listing);
        assert_eq!(post.items.len(), 3);
    }

    #[test]
    fn subtitles_are_listed_with_a_persons_ahead_of_a_machines() {
        let video = serde_json::json!({
            "title": "One video",
            "formats": [{ "format_id": "18", "url": "https://cdn.test/v.mp4", "ext": "mp4",
                          "vcodec": "avc1", "acodec": "mp4a", "height": 360 }],
            "subtitles": {
                "tr": [{ "ext": "vtt", "url": "https://cdn.test/tr.vtt", "name": "Türkçe" }],
                "live_chat": [{ "ext": "json", "url": "https://cdn.test/chat" }],
                "de": [],
            },
            "automatic_captions": {
                "tr": [{ "ext": "vtt", "url": "https://cdn.test/a-tr.vtt" }],
                "en-orig": [{ "ext": "vtt", "url": "https://cdn.test/a-en.vtt", "name": "English (Original)" }],
                "a,b": [{ "ext": "vtt", "url": "https://cdn.test/odd.vtt" }],
            },
        });
        let meta = parse_result(&video, "https://www.youtube.com/watch?v=a").unwrap();
        assert_eq!(
            meta.subtitles,
            vec![
                SubtitleTrack { language: "tr".into(), name: Some("Türkçe".into()), automatic: false, url: None },
                SubtitleTrack { language: "en-orig".into(), name: Some("English (Original)".into()), automatic: true, url: None },
            ]
        );
    }

    #[test]
    fn a_recordings_credits_and_chapters_are_kept_for_the_file() {
        let video = serde_json::json!({
            "title": "Song (Official Video)",
            "track": "Song",
            "artists": ["One", "Two"],
            "artist": "ignored",
            "album": "Album",
            "formats": [{ "format_id": "18", "url": "https://cdn.test/v.mp4", "ext": "mp4",
                          "vcodec": "avc1", "acodec": "mp4a", "height": 360 }],
            "chapters": [
                { "start_time": 0, "end_time": 5, "title": "Intro" },
                { "start_time": 5, "end_time": 5, "title": "Nothing" },
                { "start_time": 5, "end_time": 17.5, "title": "The cool thing" },
            ],
        });
        let tags = parse_result(&video, "https://www.youtube.com/watch?v=a").unwrap().file_tags;
        assert_eq!(tags.artist.as_deref(), Some("One, Two"));
        assert_eq!(tags.album.as_deref(), Some("Album"));
        assert_eq!(tags.track.as_deref(), Some("Song"));
        assert_eq!(
            tags.chapters,
            vec![
                Chapter { start_sec: 0.0, end_sec: 5.0, title: "Intro".into() },
                Chapter { start_sec: 5.0, end_sec: 17.5, title: "The cool thing".into() },
            ]
        );
    }

    /// A carousel as the engine prints it: a photo, a video, a photo.
    fn carousel() -> Value {
        let video = serde_json::json!({
            "id": "DQ3yk18DLbd",
            "title": "Video by someone",
            "formats": [
                { "format_id": "dash-1v", "url": "https://cdn.test/v.mp4", "ext": "mp4",
                  "vcodec": "vp09.00.21.08", "acodec": "none", "width": 480, "height": 480 },
                { "format_id": "dash-1a", "url": "https://cdn.test/a.m4a", "ext": "m4a",
                  "vcodec": "none", "acodec": "mp4a.40.5", "abr": 62.8 },
            ],
            "thumbnails": instagram_renditions("579688490"),
        });
        serde_json::json!({
            "_type": "playlist",
            "title": "Post by someone",
            "webpage_url": "https://www.instagram.com/p/DQ3zR6-DPGm/",
            "entries": [
                instagram_photo("DQ3zRtyjGi6", "576509622"),
                video,
                instagram_photo("DQ3zRt3DClt", "576111569"),
            ],
        })
    }

    #[test]
    fn a_carousel_becomes_a_gallery_of_its_photos_and_videos() {
        let post = parse_result(&carousel(), "https://www.instagram.com/p/DQ3zR6-DPGm/").unwrap();
        assert_eq!(post.media_kind, MediaKind::Gallery);
        assert_eq!(post.entry_count, Some(3));
        assert_eq!(post.title, "Post by someone");
        assert_eq!(post.canonical_url, "https://www.instagram.com/p/DQ3zR6-DPGm/");

        let kinds: Vec<_> = post.entries.iter().map(|item| item.media_kind).collect();
        assert_eq!(kinds, [MediaKind::Image, MediaKind::Video, MediaKind::Image]);
        assert_eq!(post.entries[1].title, "Post by someone (2)");
        assert!(post.entries[1].formats.iter().all(|format| format.kind != FormatKind::Image));
    }

    #[test]
    fn a_carousel_offers_small_pictures_for_its_grid() {
        let post = parse_result(&carousel(), "https://www.instagram.com/p/DQ3zR6-DPGm/").unwrap();

        let kinds: Vec<_> = post.items.iter().map(|item| item.kind).collect();
        assert_eq!(kinds, [MediaKind::Image, MediaKind::Video, MediaKind::Image]);
        for photo in [&post.items[0], &post.items[2]] {
            let small = photo.thumbnail_url.as_deref().unwrap();
            assert!(small.contains("s640x640"), "picked {small} for the grid");
        }
        // A video keeps its own poster, and the items themselves their originals.
        assert_eq!(post.items[1].thumbnail_url, post.entries[1].thumbnail_url);
        assert!(post.entries[0].thumbnail_url.as_deref().unwrap().contains("stp=dst-jpg_e35_tt6"));
    }

    #[test]
    fn a_grid_picture_is_the_smallest_still_sharp_at_tile_size() {
        // Stated sizes, as Pinterest gives them, around an original of none.
        let pin = serde_json::json!({ "thumbnails": [
            { "url": "https://i.pinimg.test/236x/a.jpg", "width": 236, "height": 354 },
            { "url": "https://i.pinimg.test/474x/a.jpg", "width": 474, "height": 711 },
            { "url": "https://i.pinimg.test/736x/a.jpg", "width": 736, "height": 1104 },
            { "url": "https://i.pinimg.test/originals/a.jpg" },
        ]});
        assert_eq!(grid_thumbnail(&pin).as_deref(), Some("https://i.pinimg.test/474x/a.jpg"));

        // Sizes written into the address, as Instagram does.
        let instagram = serde_json::json!({ "thumbnails": instagram_renditions("1") });
        assert!(grid_thumbnail(&instagram).unwrap().contains("s640x640"));

        // Never one the webview cannot show, however well it fits.
        let heic = serde_json::json!({ "thumbnails": [
            { "url": "https://i.pinimg.test/400x/a.heic", "width": 400, "height": 400 },
            { "url": "https://i.pinimg.test/736x/a.jpg", "width": 736, "height": 1104 },
        ]});
        assert_eq!(grid_thumbnail(&heic).as_deref(), Some("https://i.pinimg.test/736x/a.jpg"));

        let no_sizes = serde_json::json!({ "thumbnails": [{ "url": "https://cdn.test/a.jpg" }] });
        assert_eq!(grid_thumbnail(&no_sizes), None);
        assert_eq!(grid_thumbnail(&serde_json::json!({})), None);
    }

    #[test]
    fn an_item_with_nothing_to_download_is_left_out_of_a_gallery() {
        let empty = serde_json::json!({ "id": "gone", "title": "Video by someone", "formats": [] });
        let root = serde_json::json!({
            "_type": "playlist",
            "title": "Post by someone",
            "entries": [instagram_photo("a", "1"), empty, instagram_photo("b", "2")],
        });
        let post = parse_result(&root, "https://www.instagram.com/p/x/").unwrap();
        assert_eq!(post.entry_count, Some(2));

        let nothing = serde_json::json!({ "_type": "playlist", "entries": [{ "id": "gone", "formats": [] }] });
        assert_eq!(
            parse_result(&nothing, "https://www.instagram.com/p/x/").unwrap_err().code(),
            "unsupported"
        );
    }

    #[test]
    fn a_thumbnail_is_not_a_photo_where_photo_posts_do_not_exist() {
        // A premiere that has not started has a poster and no stream.
        let node = serde_json::json!({
            "id": "abc",
            "title": "Premiere",
            "formats": [],
            "live_status": "is_upcoming",
            "thumbnails": [{ "url": "https://i.ytimg.test/vi/abc/maxresdefault.jpg", "width": 1280, "height": 720 }],
        });
        assert_eq!(
            parse_metadata(&node, "https://www.youtube.com/watch?v=abc").unwrap_err().code(),
            "unsupported"
        );
    }

    /// The engine states a membership wall in a field of its own, which is
    /// what the browser link has to key on: the warning line that says the
    /// same thing is English prose and changes between releases.
    #[test]
    fn a_members_only_video_says_so_rather_than_reading_as_unsupported() {
        let node = serde_json::json!({
            "id": "abc",
            "title": "Members only",
            "formats": [],
            "availability": "subscriber_only",
            "thumbnails": [{ "url": "https://i.ytimg.test/vi/abc/maxresdefault.jpg", "width": 1280, "height": 720 }],
        });
        assert_eq!(
            parse_metadata(&node, "https://www.youtube.com/watch?v=abc")
                .unwrap_err()
                .code(),
            "membershipRequired"
        );
    }

    /// Which refusals are worth spending the stored session on. The
    /// only-images case is here because that is the shape a signed-in request
    /// takes when the engine could not decipher the formats it was served.
    #[test]
    fn a_wall_is_worth_the_session_and_an_empty_post_is_not() {
        use bridge::Site::{Other, Tiktok, Youtube};

        // The other-site session is never a retry: it is lent on the first
        // run or not at all, so no refusal earns it a second.
        for err in [
            AppError::Forbidden { status: 403, detail: "x".into() },
            AppError::MembershipRequired { detail: "x".into() },
            AppError::TiktokSignIn { detail: "x".into(), session_tried: false },
        ] {
            assert!(!worth_a_session(&err, Other), "{err:?}");
        }

        assert!(worth_a_session(
            &AppError::MembershipRequired {
                detail: "members".into()
            },
            Youtube
        ));
        assert!(worth_a_session(
            &AppError::Forbidden {
                status: 403,
                detail: "sign in".into()
            },
            Youtube
        ));
        assert!(worth_a_session(
            &AppError::Engine("ERROR: Only images are available for download".into()),
            Youtube
        ));

        assert!(!worth_a_session(
            &AppError::Unsupported("nothing to download".into()),
            Youtube
        ));
        assert!(!worth_a_session(
            &AppError::Network("timed out".into()),
            Youtube
        ));
        assert!(!worth_a_session(
            &AppError::Engine("ERROR: unable to extract player version".into()),
            Youtube
        ));

        // TikTok's session answers TikTok's own sign-in wall, once, and
        // nothing else: not a refusal it gives everyone, and not a photo post.
        assert!(worth_a_session(
            &AppError::TiktokSignIn {
                detail: "x".into(),
                session_tried: false
            },
            Tiktok
        ));
        assert!(!worth_a_session(
            &AppError::TiktokSignIn {
                detail: "x".into(),
                session_tried: true
            },
            Tiktok
        ));
        assert!(!worth_a_session(
            &AppError::Forbidden {
                status: 403,
                detail: "x".into()
            },
            Tiktok
        ));
        assert!(!worth_a_session(
            &AppError::Engine("ERROR: Only images are available for download".into()),
            Tiktok
        ));
    }

    /// A session is only ever offered to the site it came from, and a picture
    /// post on a platform that really publishes pictures must never reach for
    /// one, whatever the engine called the failure.
    #[test]
    fn each_address_is_worth_its_own_sites_session_only() {
        use bridge::Site;

        for youtube in [
            "https://www.youtube.com/watch?v=a",
            "https://youtu.be/a",
            "https://m.youtube.com/watch?v=a",
        ] {
            assert_eq!(Site::for_url(youtube), Some(Site::Youtube), "{youtube}");
        }
        for tiktok in [
            "https://www.tiktok.com/@itzmav_/video/7670756126907960589",
            "https://m.tiktok.com/v/1.html",
            "https://vm.tiktok.com/ZSq4hQv5y/",
            "https://vt.tiktok.com/ZSq4hQv5y/",
            "https://tiktok.com/@a/video/1",
        ] {
            assert_eq!(Site::for_url(tiktok), Some(Site::Tiktok), "{tiktok}");
        }
        for reddit in ["https://www.reddit.com/r/a/comments/1/x/", "https://old.reddit.com/r/a/", "https://redd.it/abc"] {
            assert_eq!(Site::for_url(reddit), Some(Site::Reddit), "{reddit}");
        }
        for x in ["https://x.com/a/status/1", "https://twitter.com/a/status/1", "https://mobile.twitter.com/a/status/1"] {
            assert_eq!(Site::for_url(x), Some(Site::X), "{x}");
        }
        for neither in [
            "https://tiktok.com.example.test/@a/video/1",
            "https://nottiktok.com/@a/video/1",
            "https://www.instagram.com/p/x/",
            "https://youtube.com.example.test/watch?v=a",
            "https://notreddit.com/r/a/",
            "https://box.com/a",
            "https://twitter.com.example.test/a",
        ] {
            assert_eq!(Site::for_url(neither), None, "{neither}");
        }

        // TikTok, Reddit and X lend theirs from the first attempt; YouTube
        // keeps its own for the walls that ask for it.
        assert!(Site::Tiktok.lent_first() && Site::Reddit.lent_first() && Site::X.lent_first());
        assert!(!Site::Youtube.lent_first() && !Site::Other.lent_first());
    }

    #[test]
    fn a_video_that_could_not_be_read_is_not_offered_as_its_poster() {
        let mut node = instagram_photo("reel", "1");
        node["duration"] = serde_json::json!(12.5);
        assert!(parse_metadata(&node, "https://www.instagram.com/reel/x/").is_err());

        let mut node = instagram_photo("drm", "1");
        node["_has_drm"] = serde_json::json!(true);
        assert!(parse_metadata(&node, "https://www.instagram.com/p/x/").is_err());
    }

    #[test]
    fn a_pinterest_image_pin_takes_the_original_and_previews_a_viewable_copy() {
        let node = serde_json::json!({
            "id": "873276184017534617",
            "title": "Pinterest video #873276184017534617",
            "description": "Mont Blanc at dawn\nmore text",
            "formats": [],
            "thumbnails": [
                { "url": "https://i.pinimg.test/236x/c3/d6/b4/c3.jpg", "width": 236, "height": 177 },
                { "url": "https://i.pinimg.test/736x/c3/d6/b4/c3.jpg", "width": 736, "height": 552 },
                { "url": "https://i.pinimg.test/originals/c3/d6/b4/c3.heic", "width": 4032, "height": 3024 },
            ],
            "thumbnail": "https://i.pinimg.test/originals/c3/d6/b4/c3.heic",
        });
        let meta = parse_metadata(&node, "https://www.pinterest.com/pin/873276184017534617/").unwrap();

        assert_eq!(meta.title, "Mont Blanc at dawn");
        let photo = &meta.formats[0];
        assert_eq!(photo.container, "heic");
        assert_eq!((photo.width, photo.height), (Some(4032), Some(3024)));
        assert_eq!(photo.quality_label, "4032x3024");
        assert_eq!(
            meta.thumbnail_url.as_deref(),
            Some("https://i.pinimg.test/736x/c3/d6/b4/c3.jpg")
        );
    }

    #[test]
    fn a_stated_size_outranks_a_guess_and_a_crop_loses_a_tie() {
        let candidate = |url: &str, width: Option<u32>, height: Option<u32>| ImageCandidate {
            url: url.to_string(),
            width,
            height,
            headers: Vec::new(),
        };
        let bounded = candidate("https://cdn.test/a.jpg?stp=dst-jpg_s1080x1080_tt6", None, None);
        let original = candidate("https://cdn.test/a.jpg?stp=dst-jpg_tt6", None, None);
        let cropped = candidate("https://cdn.test/a.jpg?stp=c0.0.1439.1439a_dst-jpg_tt6", None, None);
        let stated = candidate("https://cdn.test/a.jpg", Some(640), Some(640));

        assert!(original.rank() > bounded.rank());
        assert!(original.rank() > cropped.rank());
        assert!(bounded.rank() > stated.rank());
        assert_eq!(bounded.rank().0, 1080 * 1080);
    }

    #[test]
    fn the_reason_a_link_has_no_stream_comes_from_the_engines_warning() {
        let unsupported = || AppError::Unsupported("the source offered no downloadable stream".into());

        let stderr = "WARNING: [youtube] abc: This live event will begin in 5 hours.\n\
                      WARNING: No video formats found!\n\
                      WARNING: Requested format is not available\n";
        let err = explain_missing_streams(unsupported(), stderr);
        assert!(err.technical().is_some_and(|detail| detail.contains("live event")));

        let stderr = "WARNING: [youtube] abc: Sign in to confirm your age\nWARNING: No video formats found!\n";
        assert_eq!(explain_missing_streams(unsupported(), stderr).code(), "forbidden");

        // Nothing specific: the plain answer stands.
        let stderr = "WARNING: No video formats found!\nWARNING: Requested format is not available\n";
        assert_eq!(explain_missing_streams(unsupported(), stderr).code(), "unsupported");

        // Other failures are already explained.
        let err = AppError::Network("offline".into());
        assert_eq!(explain_missing_streams(err, stderr).code(), "network");
    }

    #[test]
    fn a_height_only_format_still_ranks_by_resolution() {
        let tall = serde_json::json!({
            "format_id": "a", "url": "https://x/1", "ext": "mp4",
            "vcodec": "h264", "height": 1080
        });
        let short = serde_json::json!({
            "format_id": "b", "url": "https://x/2", "ext": "mp4",
            "vcodec": "h264", "height": 360
        });
        let tall = parse_format(&tall).unwrap();
        let short = parse_format(&short).unwrap();
        assert!(tall.pixels() > short.pixels());
    }

    #[test]
    fn formats_sort_best_first() {
        let node = serde_json::json!({
            "title": "t",
            "formats": [
                { "format_id": "a", "url": "https://x/1", "ext": "mp4", "vcodec": "h264", "height": 360 },
                { "format_id": "b", "url": "https://x/2", "ext": "mp4", "vcodec": "h264", "height": 1080 },
                { "format_id": "c", "url": "https://x/3", "ext": "mp4", "vcodec": "h264", "height": 720 },
            ]
        });
        let meta = parse_metadata(&node, "https://example.test/x").unwrap();
        let heights: Vec<_> = meta.formats.iter().map(|f| f.height).collect();
        assert_eq!(heights, vec![Some(1080), Some(720), Some(360)]);
    }

    /// A bare HLS media playlist as the engine's generic reader lists it
    /// (2026.08.19): no codecs, no resolution, only how it is delivered.
    #[test]
    fn a_stream_that_names_nothing_about_itself_is_still_a_stream() {
        let playlist = serde_json::json!({
            "format_id": "0", "url": "https://cdn.example/hls/index.m3u8",
            "protocol": "m3u8_native", "ext": "mp4",
        });
        let format = parse_format(&playlist).unwrap();
        assert_eq!(format.kind, FormatKind::Muxed);
        assert!(format.has_video && format.has_audio);
        assert!(format.needs_engine_download);

        // The same for a plain file in a video container, and sound in a
        // sound container is sound, however it is delivered.
        let file = serde_json::json!({ "format_id": "f", "url": "https://cdn.example/v.webm", "ext": "webm" });
        assert_eq!(parse_format(&file).unwrap().kind, FormatKind::Muxed);
        let sound = serde_json::json!({
            "format_id": "a", "url": "https://cdn.example/a.m3u8", "protocol": "m3u8_native", "ext": "m4a",
        });
        let sound = parse_format(&sound).unwrap();
        assert_eq!(sound.kind, FormatKind::Audio);
        assert!(!sound.has_video);

        // Something that is none of those is still not offered.
        let unknown = serde_json::json!({ "format_id": "x", "url": "https://cdn.example/x", "ext": "bin" });
        assert!(parse_format(&unknown).is_none());

        // And the whole link now has something to download.
        let node = serde_json::json!({ "title": "index", "formats": [playlist] });
        let meta = parse_metadata(&node, "https://cdn.example/hls/index.m3u8").unwrap();
        assert_eq!(meta.media_kind, MediaKind::Video);
        let plan = crate::downloader::plan::build(
            &meta,
            crate::model::DownloadMode::Video,
            crate::model::QualityPreference::Best,
            None,
            None,
            None,
            crate::model::WatermarkPreference::Any,
        )
        .unwrap();
        assert!(plan.needs_engine);
        assert_eq!(plan.selector_for_engine(), "0");
    }

    #[test]
    fn drm_is_protection_and_not_something_that_went_wrong() {
        for stderr in [
            "ERROR: [generic] master: This video is DRM protected",
            "ERROR: [DRM] The requested site is known to use DRM protection. It will NOT be supported.",
            "ERROR: [SomeSite] 12345: This content is DRM-protected and cannot be downloaded",
        ] {
            let err = classify_engine_error(stderr);
            assert_eq!(err.code(), "protected", "misclassified: {stderr}");
            assert!(!err.retryable(), "{stderr}");
        }

        // The three letters inside an id are not a protection.
        assert_eq!(
            classify_engine_error("ERROR: [youtube] xDRMab12345: Video unavailable").code(),
            "notFound"
        );
    }

    #[test]
    fn a_protected_stream_is_reported_against_the_site_it_came_from() {
        let named = naming_the_site(
            classify_engine_error("ERROR: [generic] master: This video is DRM protected"),
            "https://www.stream.example/watch/5",
        );
        assert!(matches!(&named, AppError::Protected(site) if site == "stream.example"), "{named:?}");

        // A protection that already names its service keeps that name, and
        // nothing else is touched.
        let netflix = naming_the_site(AppError::Protected("Netflix".into()), "https://www.netflix.com/x");
        assert!(matches!(&netflix, AppError::Protected(site) if site == "Netflix"));
        let other = naming_the_site(AppError::Network("x".into()), "https://a.example/");
        assert_eq!(other.code(), "network");

        // Reported as a warning on a run told to list what it found.
        let stderr = "WARNING: [generic] master: This video is DRM protected\n\
                      WARNING: No video formats found!\n";
        let err = explain_missing_streams(
            AppError::Unsupported("the source offered no downloadable stream".into()),
            stderr,
        );
        assert_eq!(err.code(), "protected");

        // Or in a field of its own.
        let node = serde_json::json!({ "id": "x", "title": "Film", "formats": [], "_has_drm": true });
        let err = parse_metadata(&node, "https://player.example/film").unwrap_err();
        assert!(matches!(&err, AppError::Protected(site) if site == "player.example"), "{err:?}");
    }

    #[test]
    fn headers_become_engine_arguments() {
        let args = header_args(&[
            ("Referer".to_string(), "https://site.example/".to_string()),
            ("Origin".to_string(), "https://site.example".to_string()),
            ("User-Agent".to_string(), "Mozilla/5.0".to_string()),
        ]);
        assert_eq!(
            args,
            [
                "--referer",
                "https://site.example/",
                "--add-header",
                "Origin:https://site.example",
                "--add-header",
                "User-Agent:Mozilla/5.0",
            ]
        );
        assert!(header_args(&[]).is_empty());
    }
}
