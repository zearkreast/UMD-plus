//! Subtitles a page names for the video it plays, for files from sites the
//! engine has no reader for. The app fetches them itself.

use std::time::Duration;

use once_cell::sync::Lazy;
use regex::Regex;

use crate::model::{CapturedSubtitle, MediaKind, MediaMetadata, PlatformId, SourceContext, SubtitleTrack};
use crate::providers::generic::{absolutize, decode_entities};
use crate::settings::Settings;
use crate::{log_debug, log_info};

/// A page with more than this many is listing other videos' subtitles too.
const MAX_TRACKS: usize = 6;

/// Players are set up in scripts at the end of the body, past where the
/// generic reader stops.
const MAX_PAGE_BYTES: usize = 2 * 1024 * 1024;

const PAGE_LIMIT: Duration = Duration::from_secs(15);

const EXTENSIONS: &[&str] = &["vtt", "srt", "ass", "ssa"];

static TRACK_TAG: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?is)<track\b[^>]*>").expect("track tag pattern is valid"));

static HTML_LANG: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?is)<html\b[^>]*?\blang\s*=\s*["']([^"']+)["']"#).expect("html lang pattern is valid")
});

/// `subtitleUrl = "..."`, `"subUrl": "..."`, `altyazi_src: '...'`.
static SCRIPT_ADDRESS: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?i)\b(?:sub|subs|subtitles?|captions?|altyazi)[_-]?(?:url|src|file|path|link)["']?\s*[:=]\s*["']([^"'\s<>]+)["']"#,
    )
    .expect("script address pattern is valid")
});

/// `subtitle: { url: "..." }`, `tracks: [{ file: "...", kind: "captions" }]`.
static SCRIPT_OBJECT: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?is)\b(?:subtitles?|captions?|tracks?)["']?\s*:\s*\[?\s*\{([^{}]{0,600})\}"#,
    )
    .expect("script object pattern is valid")
});

static OBJECT_ADDRESS: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?i)\b(?:url|src|file)["']?\s*:\s*["']([^"'\s<>]+)["']"#).expect("object address pattern is valid")
});

static QUOTED: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"["']([^"'\s<>]{5,2000})["']"#).expect("quoted pattern is valid"));

/// Any failure leaves the metadata as it was.
pub async fn complete(
    mut metadata: MediaMetadata,
    source: Option<&SourceContext>,
    settings: &Settings,
) -> MediaMetadata {
    let captured = source.map(|source| source.subtitles.as_slice()).unwrap_or_default();
    if !captured.is_empty() && metadata.subtitles.is_empty() && metadata.media_kind == MediaKind::Video {
        metadata.subtitles = from_captured(captured);
        log_info!("providers", "the browser loaded {} subtitle track(s) for the page", metadata.subtitles.len());
        return metadata;
    }
    let page = source.and_then(|source| source.page_url.as_deref()).map(str::trim);
    let Some(page) = page.filter(|page| wants_page(&metadata, page)) else {
        return metadata;
    };
    match tokio::time::timeout(PAGE_LIMIT, read_page(page, source, settings)).await {
        Ok(Ok((html, final_url))) => {
            metadata.subtitles = find(&html, &final_url);
            if !metadata.subtitles.is_empty() {
                log_info!("providers", "the page names {} subtitle track(s)", metadata.subtitles.len());
            }
        }
        Ok(Err(err)) => log_debug!("providers", "the page could not be read for subtitles: {err}"),
        Err(_) => log_debug!("providers", "the page was too slow to read for subtitles"),
    }
    metadata
}

/// Only a file a page was playing, from a site with no reader of its own: the
/// engine reads a known site's subtitles, and the page reader already looked.
fn wants_page(metadata: &MediaMetadata, page: &str) -> bool {
    metadata.subtitles.is_empty()
        && metadata.media_kind == MediaKind::Video
        && matches!(metadata.platform, PlatformId::Direct | PlatformId::Generic)
        && metadata.provider_id != super::generic::PROVIDER_ID
        && (page.starts_with("https://") || page.starts_with("http://"))
        && page != metadata.url
        && page != metadata.canonical_url
}

async fn read_page(
    page: &str,
    source: Option<&SourceContext>,
    settings: &Settings,
) -> crate::error::AppResult<(String, String)> {
    let client = crate::net::client(settings)?;
    let mut headers = source.map(SourceContext::headers).unwrap_or_default();
    // Asked for as a fresh visit, not with the file's Referer.
    headers.retain(|(name, _)| !name.eq_ignore_ascii_case("referer") && !name.eq_ignore_ascii_case("origin"));
    let mut response = client
        .get(page)
        .headers(crate::net::header_map(&headers))
        .header(reqwest::header::ACCEPT, "text/html,application/xhtml+xml")
        .send()
        .await?;
    let status = response.status();
    if !status.is_success() {
        return Err(crate::error::AppError::from_status(status.as_u16(), "the page could not be read"));
    }
    let final_url = response.url().to_string();
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        body.extend_from_slice(&chunk);
        if body.len() >= MAX_PAGE_BYTES {
            body.truncate(MAX_PAGE_BYTES);
            break;
        }
    }
    Ok((String::from_utf8_lossy(&body).into_owned(), final_url))
}

/// Plainest statements first; one track per language.
pub fn find(html: &str, page_url: &str) -> Vec<SubtitleTrack> {
    let mut end = html.len().min(MAX_PAGE_BYTES);
    while !html.is_char_boundary(end) {
        end -= 1;
    }
    let html = &html[..end];
    let page_language = HTML_LANG
        .captures(html)
        .and_then(|found| language_code(found.get(1)?.as_str()));
    let mut found: Vec<SubtitleTrack> = Vec::new();
    let mut add = |raw: &str, language: Option<String>, name: Option<String>| {
        let Some(url) = address(raw, page_url) else {
            return;
        };
        let language = language
            .or_else(|| page_language.clone())
            .unwrap_or_else(|| "und".to_string());
        if found.len() >= MAX_TRACKS
            || found.iter().any(|track| track.url.as_deref() == Some(url.as_str()) || track.language == language)
        {
            return;
        }
        found.push(SubtitleTrack { language, name, automatic: false, url: Some(url) });
    };

    for tag in TRACK_TAG.find_iter(html) {
        let tag = tag.as_str();
        let kind = attribute(tag, "kind").unwrap_or_default().to_ascii_lowercase();
        if !matches!(kind.as_str(), "" | "subtitles" | "captions") {
            continue;
        }
        if let Some(src) = attribute(tag, "src") {
            let language = attribute(tag, "srclang").and_then(|code| language_code(&code));
            let name = attribute(tag, "label").map(|label| decode_entities(&label)).filter(|label| !label.is_empty());
            add(&src, language, name);
        }
    }
    for capture in SCRIPT_ADDRESS.captures_iter(html) {
        if let Some(value) = capture.get(1) {
            add(value.as_str(), None, None);
        }
    }
    for capture in SCRIPT_OBJECT.captures_iter(html) {
        let Some(body) = capture.get(1).map(|body| body.as_str()) else {
            continue;
        };
        if body.to_ascii_lowercase().contains("thumbnails") {
            continue;
        }
        if let Some(value) = OBJECT_ADDRESS.captures(body).and_then(|found| found.get(1)) {
            add(value.as_str(), None, None);
        }
    }
    for capture in QUOTED.captures_iter(html) {
        let Some(value) = capture.get(1).map(|value| value.as_str()) else {
            continue;
        };
        if names_subtitle_file(&unescape(value)) {
            add(value, None, None);
        }
    }
    found
}

/// What the page's player loaded, one choice each. A forced track (the lines
/// for foreign speech only) shares its language with the full one, so it is
/// told apart in the code: `tr-forced`, which still embeds as Turkish.
pub fn from_captured(captured: &[CapturedSubtitle]) -> Vec<SubtitleTrack> {
    let mut ordered: Vec<&CapturedSubtitle> = captured.iter().collect();
    ordered.sort_by_key(|track| forced(track));
    let mut tracks: Vec<SubtitleTrack> = Vec::new();
    for track in ordered {
        if tracks.iter().any(|kept| kept.url.as_deref() == Some(track.url.as_str())) {
            continue;
        }
        let base = language_code(&track.lang).unwrap_or_else(|| "und".to_string());
        let base = if forced(track) { format!("{base}-forced") } else { base };
        let mut language = base.clone();
        let mut next = 2;
        while tracks.iter().any(|kept| kept.language == language) {
            language = format!("{base}-{next}");
            next += 1;
        }
        let name = Some(track.label.trim().to_string()).filter(|label| !label.is_empty());
        tracks.push(SubtitleTrack { language, name, automatic: false, url: Some(track.url.clone()) });
    }
    tracks
}

fn forced(track: &CapturedSubtitle) -> bool {
    track.label.to_lowercase().contains("forced")
}

/// A page's value as an address to fetch, or nothing for one that cannot be
/// subtitles: a picture strip for the seek bar is a `.vtt` too.
fn address(raw: &str, page_url: &str) -> Option<String> {
    let value = unescape(raw);
    let looks_like_address =
        value.starts_with("http://") || value.starts_with("https://") || value.starts_with('/') || value.contains('/');
    if !looks_like_address {
        return None;
    }
    let url = absolutize(&value, page_url)?;
    let lower = url.to_ascii_lowercase();
    let picture = ["thumb", "sprite", "storyboard", "preview", "chapters"].iter().any(|word| lower.contains(word));
    let media = [".mp4", ".m3u8", ".mpd", ".webm", ".mkv", ".jpg", ".png", ".webp", ".js", ".css"]
        .iter()
        .any(|extension| path_of(&lower).ends_with(extension));
    (!picture && !media).then_some(url)
}

fn unescape(raw: &str) -> String {
    decode_entities(&raw.replace("\\/", "/").replace("\\u0026", "&").replace("\\u002F", "/"))
}

fn path_of(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or(url)
}

fn names_subtitle_file(value: &str) -> bool {
    let path = path_of(value);
    let file = path.rsplit('/').next().unwrap_or(path);
    value.contains('/')
        && file
            .rsplit_once('.')
            .is_some_and(|(stem, extension)| !stem.is_empty() && EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()))
}

static ATTRIBUTES: Lazy<Vec<(&'static str, Regex)>> = Lazy::new(|| {
    ["kind", "src", "srclang", "label"]
        .into_iter()
        .map(|name| (name, attribute_pattern(name)))
        .collect()
});

fn attribute_pattern(name: &str) -> Regex {
    Regex::new(&format!(r#"(?is)\b{name}\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))"#))
        .expect("attribute pattern is valid")
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let compiled;
    let pattern = match ATTRIBUTES.iter().find(|(known, _)| *known == name) {
        Some((_, pattern)) => pattern,
        None => {
            compiled = attribute_pattern(name);
            &compiled
        }
    };
    let found = pattern.captures(tag)?;
    found.get(1).or_else(|| found.get(2)).or_else(|| found.get(3)).map(|value| value.as_str().trim().to_string())
}

/// `tr`, `en-GB`: a code a player and a file name can carry.
fn language_code(raw: &str) -> Option<String> {
    let code = raw.trim().replace('_', "-");
    let usable = (2..=12).contains(&code.len())
        && code.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-')
        && code.chars().next().is_some_and(|ch| ch.is_ascii_alphabetic());
    usable.then_some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "https://anime.example/watch/4-19/";

    #[test]
    fn an_address_handed_to_a_player_script_is_a_track_in_the_language_of_the_page() {
        let html = r#"<html lang="tr"><body><script>
            const isAssSubtitle = true;
            const subtitleUrl = "https:\/\/anime.example\/wp-admin\/admin-ajax.php?action=sub&post_id=10008&sig=ab12";
            const videoUrl = "https:\/\/cdn.example\/S4B19.mp4";
        </script></body></html>"#;
        let tracks = find(html, PAGE);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].language, "tr");
        assert_eq!(
            tracks[0].url.as_deref(),
            Some("https://anime.example/wp-admin/admin-ajax.php?action=sub&post_id=10008&sig=ab12")
        );
    }

    #[test]
    fn track_elements_say_their_own_language_and_name() {
        let html = r#"<html lang="en"><video src="/v.mp4">
            <track kind="metadata" src="/cues.vtt" srclang="en">
            <track kind="subtitles" src="/subs/ep1.tr.vtt" srclang="tr" label="Türkçe">
            <track kind="captions" src="/subs/ep1.en.vtt" srclang="en" label="English">
        </video></html>"#;
        let tracks = find(html, PAGE);
        let pairs: Vec<_> = tracks.iter().map(|track| (track.language.as_str(), track.url.as_deref().unwrap())).collect();
        assert_eq!(
            pairs,
            vec![("tr", "https://anime.example/subs/ep1.tr.vtt"), ("en", "https://anime.example/subs/ep1.en.vtt")]
        );
        assert_eq!(tracks[1].name.as_deref(), Some("English"));
    }

    #[test]
    fn a_player_set_up_with_a_subtitle_object_or_a_link_to_a_file_is_read() {
        let artplayer = r#"<html lang="de"><script>new Artplayer({ url: '/v.mp4', subtitle: { url: '/sub/one.srt', type: 'srt' } })</script>"#;
        assert_eq!(find(artplayer, PAGE)[0].url.as_deref(), Some("https://anime.example/sub/one.srt"));

        let linked = r#"<a href="https://files.example/ep.ass">Altyazı</a>"#;
        let tracks = find(linked, PAGE);
        assert_eq!(tracks[0].url.as_deref(), Some("https://files.example/ep.ass"));
        assert_eq!(tracks[0].language, "und");
    }

    #[test]
    fn picture_strips_and_unrelated_addresses_are_not_subtitles() {
        let html = r#"<script>
            jwplayer().setup({ tracks: [{ file: "/thumbs/strip.vtt", kind: "thumbnails" }] });
            var submitUrl = "/form/send";
            var subscribe_link = "/join";
            var subUrl = "/media/episode.mp4";
            var label = ".vtt";
        </script>"#;
        assert!(find(html, PAGE).is_empty());
    }

    fn captured(url: &str, lang: &str, label: &str) -> CapturedSubtitle {
        CapturedSubtitle { url: url.into(), text: "WEBVTT\n".into(), lang: lang.into(), label: label.into() }
    }

    #[test]
    fn subtitles_the_browser_loaded_are_offered_with_forced_ones_told_apart() {
        let tracks = from_captured(&[
            captured("https://p.example/nsub.php?v=2", "tr", "Türkçe Forced"),
            captured("https://p.example/nsub.php?v=1", "tr", "Türkçe"),
            captured("https://p.example/nsub.php?v=3", "en", "İngilizce"),
            captured("https://p.example/nsub.php?v=4", "en", "English"),
            captured("https://p.example/nsub.php?v=1", "tr", "Türkçe"),
            captured("https://p.example/nsub.php?v=5", "", ""),
        ]);
        let pairs: Vec<_> = tracks.iter().map(|track| (track.language.as_str(), track.name.as_deref())).collect();
        assert_eq!(
            pairs,
            vec![
                ("tr", Some("Türkçe")),
                ("en", Some("İngilizce")),
                ("en-2", Some("English")),
                ("und", None),
                ("tr-forced", Some("Türkçe Forced")),
            ]
        );
        assert_eq!(tracks[0].url.as_deref(), Some("https://p.example/nsub.php?v=1"));
    }

    #[test]
    fn only_a_page_file_from_a_site_without_a_reader_is_looked_into() {
        let metadata = |platform, provider: &str, kind| MediaMetadata {
            url: "https://cdn.example/S4B19.mp4".into(),
            canonical_url: "https://cdn.example/S4B19.mp4".into(),
            platform,
            provider_id: provider.into(),
            media_kind: kind,
            ..serde_json::from_value::<MediaMetadata>(serde_json::json!({
                "url": "", "canonicalUrl": "", "platform": "direct", "platformLabel": "", "providerId": "",
                "mediaKind": "video", "title": "", "isLive": false, "formats": [],
                "watermarkSupport": "notApplicable", "warnings": [], "rangeFetchable": false,
            }))
            .unwrap()
        };
        assert!(wants_page(&metadata(PlatformId::Direct, "direct", MediaKind::Video), PAGE));
        assert!(!wants_page(&metadata(PlatformId::Direct, "direct", MediaKind::Image), PAGE));
        assert!(!wants_page(&metadata(PlatformId::Youtube, "engine", MediaKind::Video), PAGE));
        assert!(!wants_page(&metadata(PlatformId::Generic, "generic", MediaKind::Video), PAGE));
        assert!(!wants_page(&metadata(PlatformId::Direct, "direct", MediaKind::Video), "https://cdn.example/S4B19.mp4"));
    }
}
