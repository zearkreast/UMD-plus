//! Provider architecture.
//!
//! Every source adapter implements the same three-method [`MediaProvider`]
//! interface. Adding a platform means adding a module here and a branch in
//! [`analyze`] -- nothing else in the app needs to change.
//!
//! The trait is used for static dispatch rather than behind `dyn`: its methods
//! are async, the set of providers is closed and known at compile time, and
//! calling them directly keeps the resolution path allocation-free while still
//! making the shared contract explicit.
//!
//! [`photos`] is the exception to the shape: it reads only the photo posts of
//! a few platforms, and answers "not one of mine" for everything else.

pub mod anime;
pub mod captured;
pub mod detect;
pub mod direct;
pub mod engine;
pub mod generic;
pub mod instagram;
pub mod page_subtitles;
pub mod photos;
pub mod lyrics;
pub mod spotify;
pub mod subsearch;
pub mod threads;
pub mod words;
pub mod ytmusic;

use std::sync::Mutex;
use std::time::{Duration, Instant};

use once_cell::sync::Lazy;

use crate::error::{AppError, AppResult};
use crate::model::{
    DownloadRequest, FormatKind, GalleryItem, MediaFormat, MediaKind, MediaMetadata, PlatformId, SourceContext,
};
use crate::settings::Settings;
use crate::{log_debug, log_info, log_warn, tools};

use direct::DirectProvider;
use engine::EngineProvider;
use generic::GenericProvider;

/// The contract every provider satisfies.
#[allow(async_fn_in_trait)]
pub trait MediaProvider {
    /// Stable identifier, surfaced in the developer panel.
    fn id(&self) -> &'static str;

    /// Whether this provider is willing to attempt the URL at all.
    fn can_handle(&self, url: &str) -> bool;

    /// Read whatever the source publishes: title, creator, thumbnail and the
    /// list of streams that can actually be fetched. `source` is the page and
    /// headers the browser found the link with, when it came from there.
    async fn analyze(
        &self,
        url: &str,
        settings: &Settings,
        source: Option<&SourceContext>,
    ) -> AppResult<MediaMetadata>;
}

impl MediaProvider for DirectProvider {
    fn id(&self) -> &'static str {
        DirectProvider::id(self)
    }
    fn can_handle(&self, url: &str) -> bool {
        DirectProvider::can_handle(self, url)
    }
    async fn analyze(
        &self,
        url: &str,
        settings: &Settings,
        source: Option<&SourceContext>,
    ) -> AppResult<MediaMetadata> {
        DirectProvider::analyze(self, url, settings, source).await
    }
}

impl MediaProvider for EngineProvider {
    fn id(&self) -> &'static str {
        EngineProvider::id(self)
    }
    fn can_handle(&self, url: &str) -> bool {
        EngineProvider::can_handle(self, url)
    }
    async fn analyze(
        &self,
        url: &str,
        settings: &Settings,
        source: Option<&SourceContext>,
    ) -> AppResult<MediaMetadata> {
        EngineProvider::analyze(self, url, settings, source).await
    }
}

impl MediaProvider for GenericProvider {
    fn id(&self) -> &'static str {
        GenericProvider::id(self)
    }
    fn can_handle(&self, url: &str) -> bool {
        GenericProvider::can_handle(self, url)
    }
    async fn analyze(
        &self,
        url: &str,
        settings: &Settings,
        source: Option<&SourceContext>,
    ) -> AppResult<MediaMetadata> {
        GenericProvider::analyze(self, url, settings, source).await
    }
}

/// Resolution order, matching the documented provider priority:
///   0. a service that encrypts its streams, refused at once, a song shared
///      from Spotify, whose recording is found elsewhere, an Instagram
///      profile, whose engine reader is broken, and a Threads link, which the
///      engine has no reader for
///   1. a direct media file, which needs no extraction at all
///   2. a photo post the engine cannot read (X, Reddit, TikTok photo mode)
///   3. the engine, which covers the named platforms and many more
///   4. the generic page reader
///   5. unsupported
pub async fn analyze(url: &str, settings: &Settings) -> AppResult<MediaMetadata> {
    analyze_with_source(url, settings, None).await
}

/// [`analyze`] for a subscription check, which only looks for what is new: an
/// Instagram or Threads account is read to its newest page alone, one request,
/// rather than paged back through every six hours.
pub async fn analyze_newest(url: &str, settings: &Settings) -> AppResult<MediaMetadata> {
    if let Some(metadata) = instagram::analyze(url, settings, instagram::Depth::Newest).await? {
        return Ok(metadata);
    }
    if let Some(metadata) = threads::analyze(url, settings, instagram::Depth::Newest).await? {
        return Ok(metadata);
    }
    analyze(url, settings).await
}

/// [`analyze`], for a link the browser extension handed over with the page and
/// headers it was playing under. The providers that fetch the link themselves
/// send those along; the photo readers and Spotify, which only ever read pages
/// of their own platforms, have no use for them.
pub async fn analyze_with_source(
    url: &str,
    settings: &Settings,
    source: Option<&SourceContext>,
) -> AppResult<MediaMetadata> {
    let unwrapped = detect::unwrapped(url);
    let url = unwrapped.as_deref().unwrap_or(url);
    let refusal = match analyze_link(url, settings, source).await {
        Err(AppError::Canceled) => return Err(AppError::Canceled),
        Err(err) => err,
        Ok(metadata) => return Ok(page_subtitles::complete(metadata, source, settings).await),
    };
    // A post picked from a page that cannot be read here can still be had as
    // the file the browser was showing, asked for as the browser asked.
    let Some((fallback, rest)) = source.and_then(|source| {
        let fallback = source.fallback_url.as_deref().filter(|fallback| *fallback != url)?;
        Some((fallback, SourceContext { fallback_url: None, ..source.clone() }))
    }) else {
        return Err(refusal);
    };
    log_info!("providers", "{} could not be read ({refusal}); taking the file the browser showed", url);
    let fallback = detect::unwrapped(fallback).unwrap_or_else(|| fallback.to_string());
    match analyze_link(&fallback, settings, Some(&rest)).await {
        Ok(metadata) => Ok(page_subtitles::complete(metadata, Some(&rest), settings).await),
        Err(_) => Err(refusal),
    }
}

async fn analyze_link(
    url: &str,
    settings: &Settings,
    source: Option<&SourceContext>,
) -> AppResult<MediaMetadata> {
    let info = detect::classify(url)
        .ok_or_else(|| AppError::InvalidUrl(format!("not an http(s) address: {url}")))?;

    if let Some(service) = detect::protected_service(url) {
        return Err(AppError::Protected(service.to_string()));
    }
    if let Some(metadata) = spotify::analyze(url, settings).await? {
        return Ok(metadata);
    }
    if let Some(metadata) = instagram::analyze(url, settings, instagram::Depth::Full).await? {
        return Ok(metadata);
    }
    if let Some(metadata) = threads::analyze(url, settings, instagram::Depth::Full).await? {
        return Ok(metadata);
    }

    let direct = DirectProvider;
    if MediaProvider::can_handle(&direct, url) {
        log_debug!("providers", "trying direct for {}", info.host);
        match MediaProvider::analyze(&direct, url, settings, source).await {
            Ok(metadata) => return Ok(metadata),
            Err(err) => {
                // A file that 404s is a real answer; only fall through when the
                // direct read was inconclusive.
                if matches!(err, AppError::NotFound { .. } | AppError::Forbidden { .. }) {
                    return Err(err);
                }
                log_warn!("providers", "direct provider failed, falling through: {err}");
            }
        }
    }

    // One HTTP request each, so they go ahead of starting the engine: a photo
    // post answered here never costs a process launch. Anything they do not
    // recognise as a photo post, or fail to read, is the engine's to try.
    let mut mixed = None;
    let mut hidden = false;
    let mut redirected_url: Option<String> = None;
    let mut direct_fallback: Option<Box<MediaMetadata>> = None;
    match photos::analyze(url, info.platform, settings).await {
        Ok(photos::Reading::Photos(metadata)) => return Ok(*metadata),
        Ok(photos::Reading::WithVideos(post)) => mixed = Some(post),
        Ok(photos::Reading::Redirect { url: target, fallback }) => {
            redirected_url = Some(target);
            direct_fallback = fallback;
        }
        Ok(photos::Reading::Elsewhere) => {}
        Ok(photos::Reading::Hidden) => hidden = true,
        Err(err) => log_warn!("providers", "photo reader failed for {}: {err}", info.host),
    }

    let target_url = redirected_url.as_deref().unwrap_or(url);
    let target_info = redirected_url.as_deref().and_then(detect::classify);
    let effective_platform = target_info.as_ref().map_or(info.platform, |next| next.platform);
    let effective_host = target_info
        .as_ref()
        .map_or(info.host.as_str(), |next| next.host.as_str());

    if redirected_url.is_some() && MediaProvider::can_handle(&direct, target_url) {
        if let Ok(mut metadata) = MediaProvider::analyze(&direct, target_url, settings, source).await {
            metadata.url = url.to_string();
            return Ok(metadata);
        }
    }

    // The phone's engine cannot open a TikTok page (see `photos::tiktok`), so
    // there a video post is read here first and the engine is what is left.
    let tiktok = effective_platform == PlatformId::Tiktok;
    if tiktok && cfg!(target_os = "android") {
        match photos::tiktok::analyze_video(target_url, settings).await {
            Ok(Some(metadata)) => return Ok(metadata),
            Ok(None) => {}
            Err(err) => log_warn!("providers", "the TikTok page reader failed: {err}"),
        }
    }

    // Discovery runs in the background at launch, and a link shared to the
    // phone can start the app and be queued before it has finished.
    if tools::engine_path().is_none() {
        tools::discovered(settings).await;
    }
    let engine_available = tools::engine_path().is_some();
    let mut engine_error: Option<AppError> = None;

    if engine_available {
        let engine = EngineProvider;
        if MediaProvider::can_handle(&engine, target_url) {
            log_debug!("providers", "trying engine for {}", effective_host);
            match MediaProvider::analyze(&engine, target_url, settings, source).await {
                Ok(mut metadata) => {
                    if redirected_url.is_some() {
                        metadata.url = url.to_string();
                    }
                    return photos::complete(metadata, mixed, settings).await;
                }
                Err(err) => {
                    let fallback = (!matches!(err, AppError::Canceled))
                        .then(|| direct_fallback.take())
                        .flatten();
                    if let Some(fallback) = fallback {
                        log_info!(
                            "providers",
                            "engine failed for {} ({err}); using direct fallback",
                            effective_host
                        );
                        return Ok(*fallback);
                    }
                    match err {
                        AppError::Unsupported(detail) => {
                            log_debug!("providers", "engine does not know {}: {detail}", effective_host);
                            if hidden {
                                return Err(hidden_post(&detail));
                            }
                            engine_error = Some(AppError::Unsupported(detail));
                        }
                        // Refused where the page reader may still get in: an engine
                        // without `curl_cffi`, or a session TikTok will not take.
                        err if tiktok && !cfg!(target_os = "android") => {
                            match photos::tiktok::analyze_video(target_url, settings).await {
                                Ok(Some(metadata)) => {
                                    log_info!(
                                        "providers",
                                        "the engine was refused ({err}); read the TikTok page instead"
                                    );
                                    return Ok(metadata);
                                }
                                _ => return Err(err),
                            }
                        }
                        err => return Err(bare_stream_refusal(err, target_url, source)),
                    }
                }
            }
        }
    } else if let Some(fallback) = direct_fallback {
        return Ok(*fallback);
    } else if effective_platform != PlatformId::Generic {
        // A known platform with no engine installed has no other route.
        return Err(AppError::EngineMissing);
    }

    if !page_reader_may_answer(effective_platform, target_url) {
        return Err(engine_error.unwrap_or_else(|| {
            AppError::Unsupported("there is nothing to download in this post".into())
        }));
    }

    let generic = GenericProvider;
    if MediaProvider::can_handle(&generic, target_url) {
        log_debug!("providers", "trying generic for {}", effective_host);
        match MediaProvider::analyze(&generic, target_url, settings, source).await {
            Ok(mut metadata) => {
                if redirected_url.is_some() {
                    metadata.url = url.to_string();
                }
                return Ok(metadata);
            }
            Err(err) => {
                log_debug!("providers", "generic provider failed: {err}");
                if !engine_available {
                    return Err(AppError::EngineMissing);
                }
                return Err(engine_error.unwrap_or(err));
            }
        }
    }

    Err(engine_error.unwrap_or_else(|| {
        AppError::Unsupported(format!("no provider could read {}", effective_host))
    }))
}

/// A stream's address refused with no playlists behind it. The stream is rarely
/// gone: the address was only ever good for the player that asked for it.
fn bare_stream_refusal(err: AppError, url: &str, source: Option<&SourceContext>) -> AppError {
    let refused = matches!(err, AppError::NotFound { .. } | AppError::Forbidden { .. });
    let heard = source.is_some_and(|source| !source.playlists.is_empty());
    if refused && !heard && detect::is_stream_address(url) {
        return AppError::StreamLink(err.technical().unwrap_or_default());
    }
    err
}

/// What the engine finding nothing in a post means when the platform hides
/// that post from a signed-out visitor: not that it is empty, but that it takes
/// a session to see. A session the browser lent has already been tried by then.
fn hidden_post(engine_said: &str) -> AppError {
    AppError::Forbidden {
        status: 403,
        detail: format!("this post is shown only to signed-in viewers ({engine_said})"),
    }
}

/// Whether the generic page reader may answer for `url` once the engine has
/// found nothing in it.
///
/// Not for an X post: the photo reader and the engine cover its media, and the
/// page around it describes the account, so all this reader would find is the
/// avatar -- offered as if it were the post.
fn page_reader_may_answer(platform: PlatformId, url: &str) -> bool {
    !(platform == PlatformId::Twitter && photos::twitter::is_post(url))
}

// -- recent analyses -----------------------------------------------------------
//
// Pressing Download usually follows an analysis by seconds, and the download
// used to start by running that same analysis again. For the engine that means
// starting Python and, for YouTube, solving the player's JavaScript challenge
// -- the most expensive thing the app does, and on a phone enough on its own to
// heat it. An analysis the user has just seen is fresh enough to download from:
// stream URLs stay valid for hours, and a download that fails with a reused
// analysis forgets it, so the retry resolves the link anew.

/// How long an analysis may be reused. Well inside the lifetime of the signed
/// stream URLs it carries.
const RECENT_TTL: Duration = Duration::from_secs(5 * 60);
const RECENT_LIMIT: usize = 8;

struct RecentAnalysis {
    at: Instant,
    /// The address typed, and the ones the source reported for itself. A
    /// download is requested by the canonical one.
    urls: Vec<String>,
    /// Stream URLs can be tied to the network path that resolved them.
    proxy: Option<String>,
    metadata: MediaMetadata,
}

static RECENT: Lazy<Mutex<Vec<RecentAnalysis>>> = Lazy::new(|| Mutex::new(Vec::new()));

/// Keep an analysis the interface is showing, for the download that follows.
pub fn remember_analysis(input_url: &str, settings: &Settings, metadata: &MediaMetadata) {
    let mut urls = vec![input_url.to_string()];
    for url in [&metadata.url, &metadata.canonical_url] {
        if !url.is_empty() && !urls.contains(url) {
            urls.push(url.clone());
        }
    }

    let mut recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    recent.retain(|entry| entry.at.elapsed() < RECENT_TTL && !entry.urls.iter().any(|u| urls.contains(u)));
    if recent.len() >= RECENT_LIMIT {
        recent.remove(0);
    }
    recent.push(RecentAnalysis {
        at: Instant::now(),
        urls,
        proxy: settings.proxy_url.clone(),
        metadata: metadata.clone(),
    });
}

/// An analysis of `url` made moments ago under the same network settings.
pub fn recent_analysis(url: &str, settings: &Settings) -> Option<MediaMetadata> {
    let recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    recent
        .iter()
        .rev()
        .find(|entry| {
            entry.at.elapsed() < RECENT_TTL
                && entry.proxy == settings.proxy_url
                && entry.urls.iter().any(|known| known == url)
        })
        .map(|entry| entry.metadata.clone())
}

/// Drop any kept analysis of `url`, so the next attempt resolves it afresh.
pub fn forget_analysis(url: &str) {
    RECENT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|entry| !entry.urls.iter().any(|known| known == url));
}

// -- galleries -----------------------------------------------------------------

/// Metadata for a carousel, gallery or album, from its items in order.
///
/// The link as a whole previews and downloads as its first item, so that item
/// supplies the streams; the post supplies the title. Items are named after
/// the post with their position -- the source's own per-item titles are
/// usually all the same, and files named that way would only be told apart by
/// the order they happened to finish in. A single item is simply that item.
///
/// The items are also listed for the interface as `items`, which is all it
/// learns of them: enough to draw each one and say what it is, and the
/// position a download names it by.
pub fn gallery(
    title: Option<String>,
    canonical_url: Option<String>,
    mut items: Vec<MediaMetadata>,
) -> Option<MediaMetadata> {
    match items.len() {
        0 => return None,
        1 => return items.pop(),
        _ => {}
    }

    let title = title
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| items[0].title.clone());
    for (index, item) in items.iter_mut().enumerate() {
        item.title = format!("{title} ({})", index + 1);
    }

    let mut post = items[0].clone();
    post.title = title;
    if let Some(url) = canonical_url {
        post.canonical_url = url;
    }
    post.media_kind = MediaKind::Gallery;
    post.entry_count = Some(items.len() as u32);
    post.items = items
        .iter()
        .enumerate()
        .map(|(index, item)| GalleryItem {
            position: index as u32 + 1,
            kind: item.media_kind,
            thumbnail_url: item.thumbnail_url.clone(),
            // A running time of nothing, or of not-a-number, is the source
            // not knowing; the tile says "video" instead of "0:00".
            duration_sec: item.duration_sec.filter(|seconds| seconds.is_finite() && *seconds > 0.0),
        })
        .collect();
    post.entries = items;
    Some(post)
}

/// The item a download names: one entry of a gallery, or the link itself.
pub fn select_entry(metadata: MediaMetadata, entry: Option<u32>) -> AppResult<MediaMetadata> {
    // A Spotify album is a list and nothing more; as a whole it is its first
    // song, the way any other gallery is its first item.
    let listed_only = metadata.provider_id == spotify::PROVIDER_ID && metadata.music.is_none();
    let Some(position) = entry.or(listed_only.then_some(1)) else {
        return Ok(metadata);
    };
    if metadata.entries.is_empty() && position == 1 {
        return Ok(metadata);
    }

    let count = metadata.entries.len();
    let index = (position as usize).checked_sub(1);
    let MediaMetadata { entries, .. } = metadata;
    index
        .and_then(|index| entries.into_iter().nth(index))
        .ok_or_else(|| AppError::NotFound {
            status: 404,
            detail: format!("item {position} is no longer part of this post, which now has {count}"),
        })
}

/// The requests a gallery is queued as: one per item asked for, in the order
/// the source lists them, each naming its item by position and titled as it.
///
/// `positions` picks items by their 1-based place in the post; `None` takes
/// every one. A position the post does not have is refused rather than
/// skipped: the user ticked a picture they were shown, and quietly queueing
/// fewer -- or none, and still moving them to Downloads -- would hide that the
/// post changed in between.
///
/// Each item is its own task, so it has its own progress, retry and history
/// row, and that row's "download again" re-runs `entry`: the one picture, not
/// the post. Its title keeps the post's numbering, "(2)" even when the second
/// picture is the only one taken, so the file says which picture it is and a
/// later download of the third does not land beside an unnumbered twin.
pub fn gallery_requests(
    metadata: &MediaMetadata,
    request: &DownloadRequest,
    positions: Option<&[u32]>,
) -> AppResult<Vec<DownloadRequest>> {
    // A post of one item answers to position 1, as in `select_entry`.
    let count = metadata.entries.len().max(1);
    if let Some(positions) = positions {
        if positions.is_empty() {
            return Err(AppError::Other("no item of the post was picked".into()));
        }
        if let Some(missing) = positions.iter().find(|p| **p == 0 || **p as usize > count) {
            return Err(AppError::NotFound {
                status: 404,
                detail: format!("item {missing} is no longer part of this post, which now has {count}"),
            });
        }
    }
    if !metadata.listing && (metadata.entries.is_empty() || (metadata.entries.len() < 2 && positions.is_none())) {
        return Ok(vec![request.clone()]);
    }
    Ok(metadata
        .entries
        .iter()
        .enumerate()
        .filter(|(index, _)| positions.is_none_or(|picked| picked.contains(&(*index as u32 + 1))))
        .map(|(index, entry)| {
            let mut item = request.clone();
            item.title = Some(entry.title.clone());
            item.thumbnail_url = entry.thumbnail_url.clone().or_else(|| request.thumbnail_url.clone());
            // An item of a list has an address of its own, and goes by that: a
            // position would name another video the day the list grew by one.
            if metadata.listing {
                item.url = entry.canonical_url.clone();
                item.collection = Some(metadata.title.clone());
                return item;
            }
            item.entry = Some(index as u32 + 1);
            // Streams picked by hand belong to the item they were picked on.
            if index > 0 {
                item.video_format_id = None;
                item.audio_format_id = None;
            }
            item
        })
        .collect())
}

/// Make an item ready to download: a song listed from an album or playlist is
/// only looked for once its own download starts.
pub async fn prepare(item: MediaMetadata, settings: &Settings) -> AppResult<MediaMetadata> {
    if spotify::is_pending(&item) {
        return spotify::resolve(item, settings).await;
    }
    Ok(item)
}

/// A picture as a downloadable format.
///
/// The container is read from the address, which is what the CDNs these come
/// from name their files by; JPEG is the answer when the address does not say.
pub fn image_format(
    id: impl Into<String>,
    url: impl Into<String>,
    width: Option<u32>,
    height: Option<u32>,
    http_headers: Vec<(String, String)>,
) -> MediaFormat {
    let url = url.into();
    let container = detect::classify(&url)
        .and_then(|info| info.direct_extension)
        .filter(|extension| detect::is_image_extension(extension))
        .map(|extension| if extension == "jpeg" { "jpg".to_string() } else { extension })
        .unwrap_or_else(|| "jpg".to_string());

    let quality_label = match (width, height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => format!("{w}x{h}"),
        _ => "Original".to_string(),
    };

    MediaFormat {
        id: id.into(),
        kind: FormatKind::Image,
        container,
        protocol: "https".to_string(),
        has_video: false,
        has_audio: false,
        width,
        height,
        fps: None,
        vcodec: None,
        acodec: None,
        tbr: None,
        vbr: None,
        abr: None,
        filesize: None,
        filesize_approx: None,
        quality_label,
        watermarked: None,
        note: None,
        needs_engine_download: false,
        language: None,
        language_preference: None,
        url: Some(url),
        http_headers,
    }
}

/// Metadata with nothing in it, for tests to fill in what they are about.
#[cfg(test)]
pub(crate) mod tests_support {
    use crate::model::{MediaKind, MediaMetadata, PlatformId, WatermarkSupport};

    pub fn blank() -> MediaMetadata {
        MediaMetadata {
            url: "https://example.test/x".into(),
            canonical_url: "https://example.test/x".into(),
            platform: PlatformId::Youtube,
            platform_label: "YouTube".into(),
            provider_id: "engine".into(),
            media_kind: MediaKind::Video,
            title: "t".into(),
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_stream_address_says_so_rather_than_deleted() {
        let gone = || AppError::NotFound { status: 404, detail: "x".into() };
        let stream = "https://cdn.example/manifests/abc/master.txt?verify=1";

        assert_eq!(bare_stream_refusal(gone(), stream, None).code(), "streamLink");
        assert_eq!(bare_stream_refusal(gone(), "https://cdn.example/hls/a.m3u8", None).code(), "streamLink");
        assert_eq!(bare_stream_refusal(gone(), "https://site.example/post/1", None).code(), "notFound");

        let heard = SourceContext {
            playlists: vec![crate::model::CapturedPlaylist::default()],
            ..SourceContext::default()
        };
        assert_eq!(bare_stream_refusal(gone(), stream, Some(&heard)).code(), "notFound");
    }
    use crate::model::WatermarkSupport;

    // The kept analyses are process-wide, so each test uses addresses of its own.
    fn metadata(url: &str, canonical: &str) -> MediaMetadata {
        MediaMetadata {
            url: url.into(),
            canonical_url: canonical.into(),
            platform: PlatformId::Youtube,
            platform_label: "YouTube".into(),
            provider_id: "engine".into(),
            media_kind: MediaKind::Video,
            title: "t".into(),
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

    fn photo(title: &str, file: &str) -> MediaMetadata {
        MediaMetadata {
            title: title.into(),
            media_kind: MediaKind::Image,
            thumbnail_url: Some(format!("https://cdn.test/{file}")),
            formats: vec![image_format(
                "image",
                format!("https://cdn.test/{file}"),
                Some(1080),
                Some(1350),
                Vec::new(),
            )],
            ..metadata("https://example.test/p/1", "https://example.test/p/1")
        }
    }

    fn video(title: &str, file: &str, seconds: f64) -> MediaMetadata {
        let mut stream = image_format("video", format!("https://cdn.test/{file}.mp4"), Some(720), Some(1280), Vec::new());
        stream.kind = FormatKind::Muxed;
        stream.has_video = true;
        stream.has_audio = true;
        stream.container = "mp4".into();
        MediaMetadata {
            title: title.into(),
            media_kind: MediaKind::Video,
            thumbnail_url: Some(format!("https://cdn.test/{file}.jpg")),
            duration_sec: Some(seconds),
            formats: vec![stream],
            ..metadata("https://example.test/p/1", "https://example.test/p/1")
        }
    }

    /// What Home asks for a post as a whole, before it is split into items.
    fn asked() -> DownloadRequest {
        DownloadRequest {
            url: "https://example.test/p/1".into(),
            mode: crate::model::DownloadMode::Image,
            quality: crate::model::QualityPreference::Best,
            video_format_id: None,
            audio_format_id: None,
            container: None,
            watermark: crate::model::WatermarkPreference::Any,
            output_dir: None,
            title: Some("Post".into()),
            thumbnail_url: Some("https://cdn.test/cover.jpg".into()),
            platform: None,
            entry: None,
            audio_language: None,
            collection: None,
            subtitle_language: None,
            external_subtitle: None,
            embed_subtitles: false,
            subtitles_only: false,
            split_chapters: false,
            connections: None,
            source: None,
        }
    }

    fn three_photos() -> MediaMetadata {
        gallery(
            Some("Post".into()),
            None,
            vec![photo("a", "a.jpg"), photo("b", "b.jpg"), photo("c", "c.jpg")],
        )
        .unwrap()
    }

    fn entries_of(requests: &[DownloadRequest]) -> Vec<Option<u32>> {
        requests.iter().map(|request| request.entry).collect()
    }

    #[test]
    fn a_gallery_lists_its_items_for_the_interface() {
        let post = gallery(
            Some("Post".into()),
            None,
            vec![photo("a", "a.jpg"), video("b", "b", 14.0), photo("c", "c.jpg")],
        )
        .unwrap();

        let positions: Vec<u32> = post.items.iter().map(|item| item.position).collect();
        assert_eq!(positions, [1, 2, 3]);
        let kinds: Vec<MediaKind> = post.items.iter().map(|item| item.kind).collect();
        assert_eq!(kinds, [MediaKind::Image, MediaKind::Video, MediaKind::Image]);
        for (item, entry) in post.items.iter().zip(&post.entries) {
            assert_eq!(item.thumbnail_url, entry.thumbnail_url);
        }
        assert_eq!(post.items[1].duration_sec, Some(14.0));
        assert_eq!(post.items[0].duration_sec, None);

        // A running time the source did not really know is no running time.
        for unknown in [0.0, f64::NAN] {
            let post = gallery(None, None, vec![video("a", "a", unknown), photo("b", "b.jpg")]).unwrap();
            assert_eq!(post.items[0].duration_sec, None);
        }

        let single = gallery(Some("Post".into()), None, vec![photo("a", "a.jpg")]).unwrap();
        assert!(single.items.is_empty());
    }

    #[test]
    fn a_gallery_queues_only_the_items_picked_under_their_own_numbers() {
        let requests = gallery_requests(&three_photos(), &asked(), Some(&[2])).unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].entry, Some(2));
        assert_eq!(requests[0].title.as_deref(), Some("Post (2)"));
        assert_eq!(requests[0].thumbnail_url.as_deref(), Some("https://cdn.test/b.jpg"));
    }

    #[test]
    fn nothing_named_queues_every_item_in_order() {
        let post = three_photos();
        let every = gallery_requests(&post, &asked(), None).unwrap();
        assert_eq!(entries_of(&every), [Some(1), Some(2), Some(3)]);

        // In the post's order, and once each, however they were asked for.
        let some = gallery_requests(&post, &asked(), Some(&[3, 1, 3])).unwrap();
        assert_eq!(entries_of(&some), [Some(1), Some(3)]);
    }

    #[test]
    fn streams_picked_by_hand_stay_with_the_first_item() {
        let request = DownloadRequest {
            video_format_id: Some("137".into()),
            audio_format_id: Some("140".into()),
            ..asked()
        };
        let requests = gallery_requests(&three_photos(), &request, Some(&[1, 3])).unwrap();
        assert_eq!(requests[0].video_format_id.as_deref(), Some("137"));
        assert_eq!(requests[0].audio_format_id.as_deref(), Some("140"));
        assert_eq!(requests[1].entry, Some(3));
        assert_eq!(requests[1].video_format_id, None);
        assert_eq!(requests[1].audio_format_id, None);
    }

    /// What the engine makes of a playlist: three links and nothing else.
    fn listed_links() -> MediaMetadata {
        let row = |id: &str| MediaMetadata {
            title: format!("Video {id}"),
            thumbnail_url: Some(format!("https://cdn.test/{id}.jpg")),
            ..metadata(&format!("https://example.test/v/{id}"), &format!("https://example.test/v/{id}"))
        };
        MediaMetadata {
            title: "My list".into(),
            listing: true,
            entries: vec![row("a"), row("b"), row("c")],
            ..metadata("https://example.test/list", "https://example.test/list")
        }
    }

    #[test]
    fn an_item_of_a_list_is_queued_by_its_own_address_under_the_lists_name() {
        let requests = gallery_requests(&listed_links(), &asked(), Some(&[1, 3])).unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[1].url, "https://example.test/v/c");
        assert_eq!(requests[1].entry, None, "a position would go stale with the list");
        assert_eq!(requests[1].title.as_deref(), Some("Video c"));
        assert_eq!(requests[1].collection.as_deref(), Some("My list"));
        assert_eq!(requests[1].thumbnail_url.as_deref(), Some("https://cdn.test/c.jpg"));

        // A list of one is still a list: it is the video that downloads.
        let one = MediaMetadata {
            entries: listed_links().entries.into_iter().take(1).collect(),
            ..listed_links()
        };
        assert_eq!(gallery_requests(&one, &asked(), None).unwrap()[0].url, "https://example.test/v/a");
        assert!(gallery_requests(&listed_links(), &asked(), Some(&[4])).is_err());
    }

    #[test]
    fn a_position_the_post_does_not_have_is_refused() {
        let post = three_photos();
        for positions in [&[4][..], &[2, 4][..]] {
            let err = gallery_requests(&post, &asked(), Some(positions)).unwrap_err();
            assert_eq!(err.code(), "notFound");
            assert!(err.technical().is_some_and(|detail| detail.contains("now has 3")), "{err:?}");
        }
        assert_eq!(gallery_requests(&post, &asked(), Some(&[0])).unwrap_err().code(), "notFound");
        assert!(gallery_requests(&post, &asked(), Some(&[])).is_err());
    }

    #[test]
    fn a_single_item_is_queued_as_the_link_itself() {
        let single = photo("only", "a.jpg");
        for positions in [None, Some(&[1][..])] {
            let requests = gallery_requests(&single, &asked(), positions).unwrap();
            assert_eq!(requests.len(), 1);
            assert_eq!(requests[0].entry, None);
            assert_eq!(requests[0].title.as_deref(), Some("Post"));
            assert_eq!(requests[0].thumbnail_url.as_deref(), Some("https://cdn.test/cover.jpg"));
        }
        assert_eq!(gallery_requests(&single, &asked(), Some(&[2])).unwrap_err().code(), "notFound");
    }

    /// A list of one song still has its one entry, and naming it is what makes
    /// that song's download look it up.
    #[test]
    fn a_list_of_one_song_still_names_it() {
        let list = MediaMetadata {
            entries: vec![photo("Song", "a.jpg")],
            ..metadata("https://example.test/list", "https://example.test/list")
        };
        let whole = gallery_requests(&list, &asked(), None).unwrap();
        assert_eq!(entries_of(&whole), [None]);
        assert_eq!(whole[0].title.as_deref(), Some("Post"));

        let named = gallery_requests(&list, &asked(), Some(&[1])).unwrap();
        assert_eq!(entries_of(&named), [Some(1)]);
        assert_eq!(named[0].title.as_deref(), Some("Song"));
    }

    #[test]
    fn a_gallery_previews_as_its_first_item_under_the_post_title() {
        let post = gallery(
            Some("Post by someone".into()),
            Some("https://example.test/p/1/".into()),
            vec![photo("Video by someone", "a.jpg"), photo("Video by someone", "b.jpg")],
        )
        .unwrap();

        assert_eq!(post.title, "Post by someone");
        assert_eq!(post.media_kind, MediaKind::Gallery);
        assert_eq!(post.entry_count, Some(2));
        assert_eq!(post.canonical_url, "https://example.test/p/1/");
        assert_eq!(post.formats[0].url.as_deref(), Some("https://cdn.test/a.jpg"));

        let titles: Vec<_> = post.entries.iter().map(|item| item.title.as_str()).collect();
        assert_eq!(titles, ["Post by someone (1)", "Post by someone (2)"]);
    }

    #[test]
    fn a_gallery_of_one_is_just_that_item() {
        let single = gallery(Some("Post".into()), None, vec![photo("Photo by x", "a.jpg")]).unwrap();
        assert_eq!(single.title, "Photo by x");
        assert!(single.entries.is_empty());
        assert_eq!(single.entry_count, None);
        assert!(gallery(Some("Post".into()), None, Vec::new()).is_none());
    }

    #[test]
    fn a_download_names_its_item_by_position() {
        let post = gallery(
            None,
            None,
            vec![photo("first", "a.jpg"), photo("second", "b.jpg"), photo("third", "c.jpg")],
        )
        .unwrap();

        let second = select_entry(post.clone(), Some(2)).unwrap();
        assert_eq!(second.formats[0].url.as_deref(), Some("https://cdn.test/b.jpg"));
        assert!(second.entries.is_empty());

        // The link itself is the first item.
        let whole = select_entry(post.clone(), None).unwrap();
        assert_eq!(whole.formats[0].url.as_deref(), Some("https://cdn.test/a.jpg"));

        assert_eq!(select_entry(post.clone(), Some(4)).unwrap_err().code(), "notFound");
        assert_eq!(select_entry(post, Some(0)).unwrap_err().code(), "notFound");
    }

    #[test]
    fn a_single_item_answers_to_position_one() {
        let single = photo("only", "a.jpg");
        assert!(select_entry(single.clone(), Some(1)).is_ok());
        assert!(select_entry(single, Some(2)).is_err());
    }

    #[test]
    fn an_image_format_takes_its_container_from_the_address() {
        let format = image_format("i", "https://cdn.test/x/photo.jpeg?sig=1", None, None, Vec::new());
        assert_eq!(format.container, "jpg");
        assert_eq!(format.kind, FormatKind::Image);
        assert_eq!(format.quality_label, "Original");

        let format = image_format("i", "https://cdn.test/x/pin.png", Some(1536), Some(1024), Vec::new());
        assert_eq!(format.container, "png");
        assert_eq!(format.quality_label, "1536x1024");

        // No extension, or one that is not a picture: JPEG.
        assert_eq!(image_format("i", "https://cdn.test/media/abc", None, None, Vec::new()).container, "jpg");
        assert_eq!(image_format("i", "https://cdn.test/a.mp4", None, None, Vec::new()).container, "jpg");
    }

    #[test]
    fn a_download_by_the_canonical_address_finds_the_analysis_of_the_typed_one() {
        let settings = Settings::default();
        let typed = "https://youtu.be/recent-a";
        let canonical = "https://www.youtube.com/watch?v=recent-a";
        remember_analysis(typed, &settings, &metadata(typed, canonical));

        assert!(recent_analysis(canonical, &settings).is_some());
        assert!(recent_analysis(typed, &settings).is_some());
        assert!(recent_analysis("https://youtu.be/someone-else", &settings).is_none());
    }

    #[test]
    fn a_forgotten_analysis_is_not_reused() {
        let settings = Settings::default();
        let url = "https://example.test/recent-b";
        remember_analysis(url, &settings, &metadata(url, url));
        forget_analysis(url);

        assert!(recent_analysis(url, &settings).is_none());
    }

    #[test]
    fn a_different_proxy_resolves_the_link_again() {
        let settings = Settings::default();
        let url = "https://example.test/recent-c";
        remember_analysis(url, &settings, &metadata(url, url));

        let proxied = Settings {
            proxy_url: Some("socks5://127.0.0.1:1080".into()),
            ..Settings::default()
        };
        assert!(recent_analysis(url, &proxied).is_none());
    }

    #[test]
    fn an_x_post_is_never_answered_with_the_page_around_it() {
        assert!(!page_reader_may_answer(PlatformId::Twitter, "https://x.com/a/status/2113215536641265734"));
        assert!(!page_reader_may_answer(PlatformId::Twitter, "https://x.com/a/status/1/video/1"));
        // An account's own page is about the account, avatar and all.
        assert!(page_reader_may_answer(PlatformId::Twitter, "https://x.com/a"));
        assert!(page_reader_may_answer(PlatformId::Generic, "https://example.test/status/1"));
    }

    #[test]
    fn a_hidden_post_with_nothing_found_asks_for_a_session() {
        let err = hidden_post("No video could be found in this tweet");
        assert_eq!(err.code(), "forbidden");
        let AppError::Forbidden { detail, .. } = err else { unreachable!() };
        assert!(detail.contains("signed-in viewers"), "{detail}");
    }
}
