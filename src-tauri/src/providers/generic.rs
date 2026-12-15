//! Last-resort provider: read the page and see what it advertises.
//!
//! Runs only after the engine has said it does not know the site. It looks at
//! Open Graph and Twitter Card tags and at plain `<video>`/`<source>` elements
//! -- all of which are the page telling anyone who asks where its media is.
//! Nothing here defeats access control; a page that does not publish a media
//! URL simply yields no formats.

use std::collections::HashMap;

use once_cell::sync::Lazy;
use regex::Regex;

use crate::error::{AppError, AppResult};
use crate::model::{FormatKind, MediaFormat, MediaKind, MediaMetadata, SourceContext, WatermarkSupport};
use crate::providers::{detect, page_subtitles};
use crate::settings::Settings;

pub const PROVIDER_ID: &str = "generic";

/// Pages are only read far enough to reach `<head>`; a full page body is not
/// needed and could be many megabytes.
const MAX_HTML_BYTES: usize = 512 * 1024;

static META_TAG: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?is)<meta\s+[^>]*?(?:property|name)\s*=\s*["']([^"']+)["'][^>]*?content\s*=\s*["']([^"']*)["'][^>]*>"#)
        .expect("meta tag pattern is valid")
});

static META_TAG_REVERSED: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?is)<meta\s+[^>]*?content\s*=\s*["']([^"']*)["'][^>]*?(?:property|name)\s*=\s*["']([^"']+)["'][^>]*>"#)
        .expect("reversed meta tag pattern is valid")
});

static SOURCE_TAG: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?is)<(?:video|audio|source)\s+[^>]*?src\s*=\s*["']([^"']+)["']"#)
        .expect("source tag pattern is valid")
});

static JSON_LD_CONTENT_URL: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?is)"contentUrl"\s*:\s*"([^"\\]+(?:\\.[^"\\]*)*)""#)
        .expect("json-ld contentUrl pattern is valid")
});

static TITLE_TAG: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?is)<title[^>]*>(.*?)</title>").expect("title pattern is valid"));

pub struct GenericProvider;

impl GenericProvider {
    pub fn id(&self) -> &'static str {
        PROVIDER_ID
    }

    pub fn can_handle(&self, url: &str) -> bool {
        detect::classify(url).is_some()
    }

    pub async fn analyze(
        &self,
        url: &str,
        settings: &Settings,
        source: Option<&SourceContext>,
    ) -> AppResult<MediaMetadata> {
        let client = crate::net::client(settings)?;
        // Asked the way the browser that was showing it asked, when the link
        // came from one: some sites only answer a page request that arrives
        // from their own player, in a browser's name.
        let headers = source.map(SourceContext::headers).unwrap_or_default();
        let response = client
            .get(url)
            .headers(crate::net::header_map(&headers))
            .header(reqwest::header::ACCEPT, "text/html,application/xhtml+xml,*/*;q=0.8")
            .send()
            .await?;

        let status = response.status();
        if !status.is_success() {
            return Err(AppError::from_status(status.as_u16(), "the page could not be read"));
        }

        let final_url = response.url().to_string();
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        // Extensionless links (e.g. image/GIF CDNs or redirects) may answer
        // directly with a media file rather than an HTML page. Handle them as
        // direct media instead of decoding binary bytes as HTML.
        if content_type.starts_with("image/")
            || content_type.starts_with("video/")
            || content_type.starts_with("audio/")
        {
            return Ok(direct_response_metadata(
                url,
                &final_url,
                &content_type,
                response.content_length(),
                headers,
            ));
        }

        let body = response.text().await?;
        let html = page_head(&body);

        let meta_entries = collect_meta_entries(html);
        let meta = first_meta_map(&meta_entries);
        let image = ["og:image:secure_url", "og:image", "twitter:image"]
            .iter()
            .find_map(|key| meta.get(*key))
            .and_then(|value| absolutize(value, &final_url));

        let formats = extract_page_formats(html, &meta_entries, image.as_deref(), &final_url);

        if formats.is_empty() {
            return Err(AppError::Unsupported(
                "the page does not publish a media file".into(),
            ));
        }

        let media_kind = match formats[0].kind {
            FormatKind::Image => MediaKind::Image,
            FormatKind::Audio => MediaKind::Audio,
            _ => MediaKind::Video,
        };

        let title = meta
            .get("og:title")
            .or_else(|| meta.get("twitter:title"))
            .cloned()
            .or_else(|| {
                TITLE_TAG
                    .captures(html)
                    .and_then(|c| c.get(1))
                    .map(|m| decode_entities(m.as_str().trim()))
            })
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| {
                detect::classify(&final_url)
                    .map(|info| info.host)
                    .unwrap_or_else(|| "Untitled".to_string())
            });

        let platform = detect::detect_platform(&final_url);

        Ok(MediaMetadata {
            url: url.to_string(),
            canonical_url: meta
                .get("og:url")
                .cloned()
                .unwrap_or_else(|| final_url.clone()),
            platform,
            platform_label: platform.label().to_string(),
            provider_id: PROVIDER_ID.to_string(),
            // What this provider finds is whatever the page had lying in its
            // markup. Nothing here can promise a seekable stream.
            range_fetchable: false,
            media_kind,
            title: decode_entities(&title),
            creator: meta
                .get("og:site_name")
                .cloned()
                .or_else(|| detect::classify(&final_url).map(|info| info.host)),
            description: meta
                .get("og:description")
                .or_else(|| meta.get("description"))
                .map(|value| decode_entities(value).chars().take(400).collect()),
            thumbnail_url: image,
            duration_sec: meta
                .get("og:video:duration")
                .or_else(|| meta.get("video:duration"))
                .and_then(|value| value.parse::<f64>().ok()),
            view_count: None,
            like_count: None,
            upload_date: None,
            is_live: false,
            formats,
            entry_count: None,
            watermark_support: WatermarkSupport::NotApplicable,
            warnings: vec!["generic".to_string()],
            entries: Vec::new(),
            tracks: Vec::new(),
            items: Vec::new(),
            music: None,
            listing: false,
            list_url: None,
            subtitles: if media_kind == MediaKind::Video {
                page_subtitles::find(&body, &final_url)
            } else {
                Vec::new()
            },
            file_tags: Default::default(),
        })
    }
}

/// The first `MAX_HTML_BYTES` of a page, cut where a character begins. Few
/// pages are all ASCII, and a body that is not text at all decodes into
/// three-byte replacement characters; slicing inside one would panic.
fn page_head(body: &str) -> &str {
    let mut end = body.len().min(MAX_HTML_BYTES);
    while !body.is_char_boundary(end) {
        end -= 1;
    }
    &body[..end]
}

fn direct_response_metadata(
    original_url: &str,
    final_url: &str,
    content_type: &str,
    content_length: Option<u64>,
    http_headers: Vec<(String, String)>,
) -> MediaMetadata {
    let info = detect::classify(final_url).or_else(|| detect::classify(original_url));
    let (kind, media_kind, fallback_ext) = if content_type.starts_with("image/") {
        (FormatKind::Image, MediaKind::Image, "jpg")
    } else if content_type.starts_with("audio/") {
        (FormatKind::Audio, MediaKind::Audio, "mp3")
    } else {
        (FormatKind::Muxed, MediaKind::Video, "mp4")
    };

    let container = detect::extension_for_mime(content_type)
        .map(str::to_string)
        .or_else(|| info.as_ref().and_then(|i| i.direct_extension.clone()))
        .unwrap_or_else(|| fallback_ext.to_string());

    let title = info
        .as_ref()
        .and_then(|i| {
            let name = i
                .path
                .split(['?', '#'])
                .next()
                .unwrap_or("")
                .rsplit('/')
                .next()
                .filter(|v| !v.is_empty())?;
            let decoded = urlencoding::decode(name)
                .map(|d| d.into_owned())
                .unwrap_or_else(|_| name.to_string());
            Some(
                decoded
                    .rsplit_once('.')
                    .map(|(stem, _)| stem.to_string())
                    .unwrap_or(decoded),
            )
        })
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "download".to_string());

    let platform = detect::detect_platform(final_url);
    let format = MediaFormat {
        id: "generic-0".to_string(),
        kind,
        container,
        protocol: "https".to_string(),
        has_video: matches!(kind, FormatKind::Muxed),
        has_audio: matches!(kind, FormatKind::Muxed | FormatKind::Audio),
        width: None,
        height: None,
        fps: None,
        vcodec: None,
        acodec: None,
        tbr: None,
        vbr: None,
        abr: None,
        filesize: content_length,
        filesize_approx: None,
        quality_label: "Original".to_string(),
        watermarked: None,
        note: None,
        needs_engine_download: false,
        language: None,
        language_preference: None,
        url: Some(final_url.to_string()),
        http_headers,
    };

    MediaMetadata {
        url: original_url.to_string(),
        canonical_url: final_url.to_string(),
        platform,
        platform_label: platform.label().to_string(),
        provider_id: PROVIDER_ID.to_string(),
        range_fetchable: false,
        media_kind,
        title,
        creator: info.map(|i| i.host),
        description: None,
        thumbnail_url: matches!(kind, FormatKind::Image).then(|| final_url.to_string()),
        duration_sec: None,
        view_count: None,
        like_count: None,
        upload_date: None,
        is_live: false,
        formats: vec![format],
        entry_count: None,
        watermark_support: WatermarkSupport::NotApplicable,
        warnings: vec!["generic".to_string()],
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

/// All `<meta>` tags in document order, so repeated `og:video` / `og:image`
/// blocks keep their paired `:type` hints.
fn collect_meta_entries(html: &str) -> Vec<(String, String)> {
    let mut entries: Vec<(usize, String, String)> = Vec::new();
    for capture in META_TAG.captures_iter(html) {
        if let (Some(full), Some(key), Some(value)) = (capture.get(0), capture.get(1), capture.get(2)) {
            entries.push((
                full.start(),
                key.as_str().to_ascii_lowercase(),
                decode_entities(value.as_str()),
            ));
        }
    }
    // Attribute order is not fixed in HTML, so `content` may precede `property`.
    for capture in META_TAG_REVERSED.captures_iter(html) {
        if let (Some(full), Some(value), Some(key)) = (capture.get(0), capture.get(1), capture.get(2)) {
            entries.push((
                full.start(),
                key.as_str().to_ascii_lowercase(),
                decode_entities(value.as_str()),
            ));
        }
    }
    entries.sort_by_key(|(pos, _, _)| *pos);
    entries.into_iter().map(|(_, k, v)| (k, v)).collect()
}

fn first_meta_map(entries: &[(String, String)]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for (key, value) in entries {
        map.entry(key.clone()).or_insert_with(|| value.clone());
    }
    map
}

#[cfg(test)]
fn collect_meta(html: &str) -> HashMap<String, String> {
    first_meta_map(&collect_meta_entries(html))
}

fn is_video_meta_key(key: &str) -> bool {
    matches!(
        key,
        "og:video:secure_url" | "og:video:url" | "og:video" | "twitter:player:stream"
    )
}

fn is_image_meta_key(key: &str) -> bool {
    matches!(key, "og:image:secure_url" | "og:image:url" | "og:image" | "twitter:image")
}

/// Find the `:type` meta tag paired with `entries[index]`, stopping at the next
/// URL tag of the same group so one block's MIME type never bleeds into another.
fn paired_mime<'a>(
    entries: &'a [(String, String)],
    index: usize,
    type_key: &str,
    is_group_url: fn(&str) -> bool,
) -> Option<&'a str> {
    for (key, value) in entries.get(index + 1..)? {
        if key == type_key {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
        if is_group_url(key) {
            break;
        }
    }
    None
}

/// Pages like Giphy and Tenor often list an HTML/Flash embed player under
/// `og:video` ahead of the real `.mp4` or `.gif`.
fn looks_like_non_media_url(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or(url).to_ascii_lowercase();
    if path.ends_with(".html")
        || path.ends_with(".htm")
        || path.ends_with(".swf")
        || path.ends_with(".php")
        || path.ends_with(".asp")
        || path.ends_with(".aspx")
    {
        return true;
    }
    if path.contains("/embed/")
        && !path.contains(".m3u8")
        && !path.contains(".mpd")
        && detect::classify(url)
            .and_then(|info| info.direct_extension)
            .is_none()
    {
        return true;
    }
    false
}

fn extract_page_formats(
    html: &str,
    meta_entries: &[(String, String)],
    primary_image: Option<&str>,
    final_url: &str,
) -> Vec<MediaFormat> {
    let mut formats = Vec::new();

    // Video first: a page with both a video and a poster image means video.
    for (index, (key, candidate)) in meta_entries.iter().enumerate() {
        if !is_video_meta_key(key) {
            continue;
        }
        let mime_hint = paired_mime(meta_entries, index, "og:video:type", is_video_meta_key);
        if mime_hint.is_some_and(detect::is_non_media_mime) {
            continue;
        }
        if let Some(abs) = absolutize(candidate, final_url) {
            if looks_like_non_media_url(&abs) {
                continue;
            }
        }
        push_format(&mut formats, candidate, final_url, FormatKind::Muxed, mime_hint);
    }

    if formats.is_empty() {
        for capture in SOURCE_TAG.captures_iter(html).take(6) {
            if let Some(src) = capture.get(1) {
                push_format(&mut formats, src.as_str(), final_url, FormatKind::Muxed, None);
            }
        }
    }

    if formats.is_empty() {
        for (key, candidate) in meta_entries {
            if matches!(key.as_str(), "og:audio:secure_url" | "og:audio" | "twitter:audio:stream") {
                push_format(&mut formats, candidate, final_url, FormatKind::Audio, None);
            }
        }
    }

    // GIF hosting pages (e.g. Tenor, Giphy) publish an MP4 under `og:video` and
    // the native `.gif` under `og:image`. Keep any GIF `og:image` alongside the
    // video so the user can download either the MP4 or the original GIF.
    for (index, (key, candidate)) in meta_entries.iter().enumerate() {
        if !is_image_meta_key(key) {
            continue;
        }
        let mime_hint = paired_mime(meta_entries, index, "og:image:type", is_image_meta_key);
        let is_gif_mime = mime_hint
            .and_then(detect::extension_for_mime)
            .is_some_and(|ext| ext == "gif");
        let is_gif_url = absolutize(candidate, final_url)
            .and_then(|abs| detect::classify(&abs).and_then(|i| i.direct_extension))
            .is_some_and(|ext| ext == "gif");
        if is_gif_mime || is_gif_url {
            push_format(&mut formats, candidate, final_url, FormatKind::Image, mime_hint);
        }
    }

    if formats.is_empty() {
        if let Some(image_url) = primary_image {
            push_format(&mut formats, image_url, final_url, FormatKind::Image, None);
        }
    }

    // Last fallback: structured JSON-LD `"contentUrl"` fields pointing at real
    // media files (common on GIF/image hosting pages).
    if formats.is_empty() {
        for capture in JSON_LD_CONTENT_URL.captures_iter(html).take(6) {
            let Some(raw) = capture.get(1).map(|m| m.as_str()) else {
                continue;
            };
            let unescaped = raw.replace("\\/", "/");
            let Some(abs) = absolutize(&unescaped, final_url) else {
                continue;
            };
            let Some(ext) = detect::classify(&abs).and_then(|i| i.direct_extension) else {
                continue;
            };
            let kind = if detect::is_image_extension(&ext) {
                FormatKind::Image
            } else if detect::is_audio_extension(&ext) {
                FormatKind::Audio
            } else {
                FormatKind::Muxed
            };
            push_format(&mut formats, &abs, final_url, kind, None);
        }
    }

    formats
}

fn push_format(
    formats: &mut Vec<MediaFormat>,
    candidate: &str,
    base: &str,
    kind: FormatKind,
    mime_hint: Option<&str>,
) {
    let Some(absolute) = absolutize(candidate, base) else {
        return;
    };
    if formats.iter().any(|existing| existing.url.as_deref() == Some(absolute.as_str())) {
        return;
    }

    let extension = detect::classify(&absolute)
        .and_then(|info| info.direct_extension)
        .or_else(|| mime_hint.and_then(detect::extension_for_mime).map(str::to_string))
        .unwrap_or_else(|| match kind {
            FormatKind::Image => "jpg".to_string(),
            FormatKind::Audio => "mp3".to_string(),
            _ => "mp4".to_string(),
        });

    // Some pages advertise a `.gif` inside `og:video`. Treat image extensions
    // (or `image/*` MIME types) as image formats with no audio track.
    let kind = if detect::is_image_extension(&extension)
        || mime_hint.is_some_and(|m| m.trim().to_ascii_lowercase().starts_with("image/"))
    {
        FormatKind::Image
    } else {
        kind
    };

    // A manifest advertised in a meta tag still needs a segmented downloader.
    let segmented = absolute.contains(".m3u8") || absolute.contains(".mpd");

    formats.push(MediaFormat {
        id: format!("generic-{}", formats.len()),
        kind,
        container: extension,
        protocol: if segmented { "m3u8".to_string() } else { "https".to_string() },
        has_video: matches!(kind, FormatKind::Muxed),
        has_audio: matches!(kind, FormatKind::Muxed | FormatKind::Audio),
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
        needs_engine_download: segmented,
        language: None,
        language_preference: None,
        url: Some(absolute),
        http_headers: Vec::new(),
    });
}

/// Resolve a possibly-relative URL against the page it came from.
pub(crate) fn absolutize(candidate: &str, base: &str) -> Option<String> {
    let candidate = candidate.trim();
    if candidate.is_empty() {
        return None;
    }

    if candidate.starts_with("http://") || candidate.starts_with("https://") {
        return Some(candidate.to_string());
    }
    // Anything else with a scheme (data:, blob:, javascript:) is not fetchable.
    if candidate.contains("://") || candidate.starts_with("data:") || candidate.starts_with("javascript:") {
        return None;
    }

    let (scheme, rest) = base.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;

    if let Some(stripped) = candidate.strip_prefix("//") {
        return Some(format!("{scheme}://{stripped}"));
    }
    if candidate.starts_with('/') {
        return Some(format!("{scheme}://{authority}{candidate}"));
    }

    let base_path = rest
        .get(authority.len()..)
        .unwrap_or("/")
        .split(['?', '#'])
        .next()
        .unwrap_or("/");
    let directory = base_path.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("");
    Some(format!("{scheme}://{authority}{directory}/{candidate}"))
}

/// Only the entities that actually show up in meta tags. A full HTML entity
/// table would be dead weight for the handful that matter here.
pub(crate) fn decode_entities(input: &str) -> String {
    let mut out = input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ");

    // Numeric references, e.g. &#8217;
    while let Some(start) = out.find("&#") {
        let Some(end) = out[start..].find(';').map(|index| start + index) else {
            break;
        };
        let body = &out[start + 2..end];
        let parsed = if let Some(hex) = body.strip_prefix('x').or_else(|| body.strip_prefix('X')) {
            u32::from_str_radix(hex, 16).ok()
        } else {
            body.parse::<u32>().ok()
        };
        match parsed.and_then(char::from_u32) {
            Some(ch) => out.replace_range(start..=end, &ch.to_string()),
            // Leave an unparseable reference alone, but stop scanning so this
            // cannot loop forever on the same position.
            None => break,
        }
    }

    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_page_is_cut_between_characters() {
        // A video file read as a page: replacement characters, three bytes
        // each, one of them straddling the limit.
        let body = "\u{FFFD}".repeat(MAX_HTML_BYTES / 3 + 1);
        assert!(!body.is_char_boundary(MAX_HTML_BYTES));

        let head = page_head(&body);
        assert_eq!(head.len(), MAX_HTML_BYTES - MAX_HTML_BYTES % 3);
        assert!(head.chars().all(|c| c == '\u{FFFD}'));

        assert_eq!(page_head("<title>kısa</title>"), "<title>kısa</title>");
    }

    #[test]
    fn reads_open_graph_tags_in_either_attribute_order() {
        let html = r#"
            <meta property="og:title" content="Hello">
            <meta content="https://cdn.test/v.mp4" property="og:video">
        "#;
        let meta = collect_meta(html);
        assert_eq!(meta.get("og:title").map(String::as_str), Some("Hello"));
        assert_eq!(
            meta.get("og:video").map(String::as_str),
            Some("https://cdn.test/v.mp4")
        );
    }

    #[test]
    fn resolves_relative_urls_against_the_page() {
        let base = "https://host.test/a/b/page.html";
        assert_eq!(
            absolutize("/x/v.mp4", base).as_deref(),
            Some("https://host.test/x/v.mp4")
        );
        assert_eq!(
            absolutize("v.mp4", base).as_deref(),
            Some("https://host.test/a/b/v.mp4")
        );
        assert_eq!(
            absolutize("//cdn.test/v.mp4", base).as_deref(),
            Some("https://cdn.test/v.mp4")
        );
        assert_eq!(
            absolutize("https://other.test/v.mp4", base).as_deref(),
            Some("https://other.test/v.mp4")
        );
    }

    #[test]
    fn rejects_non_fetchable_schemes() {
        let base = "https://host.test/page";
        assert!(absolutize("data:video/mp4;base64,AAAA", base).is_none());
        assert!(absolutize("javascript:void(0)", base).is_none());
        assert!(absolutize("", base).is_none());
    }

    #[test]
    fn decodes_the_entities_that_appear_in_meta_tags() {
        assert_eq!(decode_entities("a &amp; b &#39;c&#39;"), "a & b 'c'");
        assert_eq!(decode_entities("&#x2019;"), "\u{2019}");
    }

    #[test]
    fn an_undecodable_entity_does_not_loop() {
        assert_eq!(decode_entities("&#zz; tail"), "&#zz; tail");
    }

    #[test]
    fn a_manifest_url_is_marked_for_the_engine() {
        let mut formats = Vec::new();
        push_format(
            &mut formats,
            "https://cdn.test/stream.m3u8",
            "https://host.test/",
            FormatKind::Muxed,
            None,
        );
        assert!(formats[0].needs_engine_download);
    }

    #[test]
    fn duplicate_sources_are_collapsed() {
        let mut formats = Vec::new();
        push_format(&mut formats, "https://cdn.test/v.mp4", "https://h/", FormatKind::Muxed, None);
        push_format(&mut formats, "https://cdn.test/v.mp4", "https://h/", FormatKind::Muxed, None);
        assert_eq!(formats.len(), 1);
    }

    #[test]
    fn skips_html_embed_og_video_and_keeps_mp4_plus_native_gif_image() {
        let html = r#"
            <meta property="og:video" content="https://giphy.com/embed/abc123">
            <meta property="og:video:type" content="text/html">
            <meta property="og:video" content="https://media.giphy.com/media/abc123/giphy.mp4">
            <meta property="og:video:type" content="video/mp4">
            <meta property="og:image" content="https://media.giphy.com/media/abc123/giphy.gif">
            <meta property="og:image:type" content="image/gif">
        "#;
        let entries = collect_meta_entries(html);
        let formats = extract_page_formats(
            html,
            &entries,
            Some("https://media.giphy.com/media/abc123/giphy.gif"),
            "https://giphy.com/gifs/abc123",
        );

        assert_eq!(formats.len(), 2);
        assert_eq!(formats[0].container, "mp4");
        assert_eq!(formats[0].kind, FormatKind::Muxed);
        assert_eq!(formats[1].container, "gif");
        assert_eq!(formats[1].kind, FormatKind::Image);
        assert!(!formats[1].has_audio);
    }

    #[test]
    fn gif_inside_og_video_is_classified_as_silent_image() {
        let html = r#"
            <meta property="og:video" content="https://cdn.test/anim.gif">
            <meta property="og:video:type" content="image/gif">
        "#;
        let entries = collect_meta_entries(html);
        let formats = extract_page_formats(html, &entries, None, "https://site.test/gif");

        assert_eq!(formats.len(), 1);
        assert_eq!(formats[0].container, "gif");
        assert_eq!(formats[0].kind, FormatKind::Image);
        assert!(!formats[0].has_video);
        assert!(!formats[0].has_audio);
    }

    #[test]
    fn json_ld_content_url_fallback_finds_gif() {
        let html = r#"
            <script type="application/ld+json">
            {"@type":"ImageObject","contentUrl":"https:\/\/media.tenor.com\/abc\/wave.gif"}
            </script>
        "#;
        let entries = collect_meta_entries(html);
        let formats = extract_page_formats(html, &entries, None, "https://tenor.com/view/wave");

        assert_eq!(formats.len(), 1);
        assert_eq!(formats[0].container, "gif");
        assert_eq!(formats[0].kind, FormatKind::Image);
        assert_eq!(formats[0].url.as_deref(), Some("https://media.tenor.com/abc/wave.gif"));
    }
}
