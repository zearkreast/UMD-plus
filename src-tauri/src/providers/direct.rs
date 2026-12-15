//! Direct media files.
//!
//! When a URL already points at a media file there is nothing to extract, so
//! this provider asks the server what it is holding and hands back a single
//! format. It runs before the engine because a one-request HEAD is far cheaper
//! than starting an extractor process.

use crate::error::{AppError, AppResult};
use crate::model::{
    FormatKind, MediaFormat, MediaKind, MediaMetadata, PlatformId, SourceContext, WatermarkSupport,
};
use crate::providers::detect;
use crate::settings::Settings;

pub const PROVIDER_ID: &str = "direct";

pub struct DirectProvider;

impl DirectProvider {
    pub fn id(&self) -> &'static str {
        PROVIDER_ID
    }

    /// Only claims URLs that end in a media extension on a host with no
    /// dedicated platform, so a Reddit page ending in `.mp4` still goes to the
    /// engine, which knows how to read the post around it.
    pub fn can_handle(&self, url: &str) -> bool {
        detect::classify(url).is_some_and(|info| {
            info.direct_extension.is_some()
                && (info.platform == PlatformId::Generic || detect::is_media_host(&info.host))
        })
    }

    pub async fn analyze(
        &self,
        url: &str,
        settings: &Settings,
        source: Option<&SourceContext>,
    ) -> AppResult<MediaMetadata> {
        let info = detect::classify(url)
            .ok_or_else(|| AppError::InvalidUrl("the address could not be parsed".into()))?;
        let extension = info
            .direct_extension
            .clone()
            .ok_or_else(|| AppError::Unsupported("not a direct media file".into()))?;

        let client = crate::net::client(settings)?;

        // A file a page was playing is often only served to a request that
        // names that page. The probe asks the way the browser did, and the
        // format keeps the same headers so the download does too.
        let http_headers = source.map(SourceContext::headers).unwrap_or_default();

        // Some CDNs refuse HEAD. A ranged GET for a single byte gets the same
        // headers and is universally supported.
        let response = client
            .get(url)
            .headers(crate::net::header_map(&http_headers))
            .header(reqwest::header::RANGE, "bytes=0-0")
            .send()
            .await?;

        let status = response.status();
        if !status.is_success() && status.as_u16() != 206 {
            return Err(AppError::from_status(status.as_u16(), "the file could not be read"));
        }

        let headers = response.headers();
        let content_type = headers
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        // A `.gif` or `.mp4` URL that answers with HTML is a viewer page, not
        // the file itself; refusing it here lets the engine or page reader
        // extract the real media from the page instead of saving HTML as `.gif`.
        if detect::is_non_media_mime(&content_type) {
            return Err(AppError::Unsupported(
                "the address returned a web page, not a media file".into(),
            ));
        }

        // With a ranged request the length arrives in Content-Range, not
        // Content-Length (which describes the single returned byte).
        let total = headers
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.rsplit('/').next()?.parse::<u64>().ok())
            .or_else(|| {
                if status.as_u16() == 206 {
                    None
                } else {
                    response.content_length()
                }
            });

        let resumable = status.as_u16() == 206
            || headers
                .get(reqwest::header::ACCEPT_RANGES)
                .and_then(|value| value.to_str().ok())
                .is_some_and(|value| value.contains("bytes"));

        // Prefer what the server actually sent over what the URL happened to
        // end with: e.g. `preview.redd.it/x.gif?format=mp4` serves `video/mp4`,
        // and saving MP4 bytes under `.gif` confuses players and converters.
        let container = detect::extension_for_mime(&content_type)
            .map(str::to_string)
            .unwrap_or(extension);

        let (kind, media_kind) = if content_type.starts_with("image/") {
            (FormatKind::Image, MediaKind::Image)
        } else if content_type.starts_with("audio/") {
            (FormatKind::Audio, MediaKind::Audio)
        } else if content_type.starts_with("video/") {
            (FormatKind::Muxed, MediaKind::Video)
        } else if detect::is_image_extension(&container) {
            (FormatKind::Image, MediaKind::Image)
        } else if detect::is_audio_extension(&container) {
            (FormatKind::Audio, MediaKind::Audio)
        } else {
            (FormatKind::Muxed, MediaKind::Video)
        };

        let file_name = info
            .path
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .rsplit('/')
            .next()
            .filter(|value| !value.is_empty())
            .map(|value| urlencoding::decode(value).map(|d| d.into_owned()).unwrap_or_else(|_| value.to_string()))
            .unwrap_or_else(|| "download".to_string());

        let title = file_name
            .rsplit_once('.')
            .map(|(stem, _)| stem.to_string())
            .unwrap_or(file_name);

        let quality_label = match kind {
            FormatKind::Image => "Original".to_string(),
            FormatKind::Audio => "Original audio".to_string(),
            _ => "Original".to_string(),
        };

        let format = MediaFormat {
            id: "direct".to_string(),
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
            filesize: total,
            filesize_approx: None,
            quality_label,
            watermarked: None,
            note: (!resumable).then(|| "no-resume".to_string()),
            needs_engine_download: false,
            language: None,
            language_preference: None,
            url: Some(url.to_string()),
            http_headers,
        };

        Ok(MediaMetadata {
            url: url.to_string(),
            canonical_url: url.to_string(),
            platform: PlatformId::Direct,
            platform_label: PlatformId::Direct.label().to_string(),
            provider_id: PROVIDER_ID.to_string(),
            media_kind,
            // A plain file over HTTP does support byte ranges, but nothing here
            // knows where a second lands in it: that would mean reading the
            // file's index first, which is the download this would have saved.
            range_fetchable: false,
            title,
            creator: Some(info.host),
            description: None,
            thumbnail_url: matches!(kind, FormatKind::Image).then(|| url.to_string()),
            duration_sec: None,
            view_count: None,
            like_count: None,
            upload_date: None,
            is_live: false,
            formats: vec![format],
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
}
