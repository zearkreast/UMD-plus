//! Serialised types shared with the React layer.
//!
//! Every type here has a hand-written counterpart in `src/types/index.ts`.
//! They are kept structurally identical on purpose: `camelCase` on the wire,
//! `snake_case` in Rust, same names on both sides.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlatformId {
    Youtube,
    Tiktok,
    Instagram,
    Twitter,
    Threads,
    Reddit,
    Facebook,
    Twitch,
    Pinterest,
    Vimeo,
    Dailymotion,
    Soundcloud,
    Spotify,
    Direct,
    Generic,
    Unknown,
}

impl PlatformId {
    pub fn label(self) -> &'static str {
        match self {
            Self::Youtube => "YouTube",
            Self::Tiktok => "TikTok",
            Self::Instagram => "Instagram",
            Self::Twitter => "X",
            Self::Threads => "Threads",
            Self::Reddit => "Reddit",
            Self::Facebook => "Facebook",
            Self::Twitch => "Twitch",
            Self::Pinterest => "Pinterest",
            Self::Vimeo => "Vimeo",
            Self::Dailymotion => "Dailymotion",
            Self::Soundcloud => "SoundCloud",
            Self::Spotify => "Spotify",
            Self::Direct => "Direct file",
            Self::Generic => "Web page",
            Self::Unknown => "Unknown",
        }
    }

    /// Short, filesystem-safe token used in file name templates.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Youtube => "youtube",
            Self::Tiktok => "tiktok",
            Self::Instagram => "instagram",
            Self::Twitter => "x",
            Self::Threads => "threads",
            Self::Reddit => "reddit",
            Self::Facebook => "facebook",
            Self::Twitch => "twitch",
            Self::Pinterest => "pinterest",
            Self::Vimeo => "vimeo",
            Self::Dailymotion => "dailymotion",
            Self::Soundcloud => "soundcloud",
            Self::Spotify => "spotify",
            Self::Direct => "direct",
            Self::Generic => "web",
            Self::Unknown => "media",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MediaKind {
    Video,
    Audio,
    Image,
    Gallery,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FormatKind {
    /// Video and audio already interleaved in one stream.
    Muxed,
    Video,
    Audio,
    Image,
}

/// Whether a watermark-free rendition is genuinely obtainable.
///
/// The app never removes a watermark; it only reports what the source offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WatermarkSupport {
    NotApplicable,
    CleanAvailable,
    WatermarkedOnly,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaFormat {
    pub id: String,
    pub kind: FormatKind,
    pub container: String,
    pub protocol: String,
    pub has_video: bool,
    pub has_audio: bool,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub vcodec: Option<String>,
    pub acodec: Option<String>,
    pub tbr: Option<f64>,
    pub vbr: Option<f64>,
    pub abr: Option<f64>,
    pub filesize: Option<u64>,
    pub filesize_approx: Option<u64>,
    pub quality_label: String,
    pub watermarked: Option<bool>,
    pub note: Option<String>,
    /// The language its sound is spoken in, when the source says: one video
    /// can carry its original track and several dubs.
    #[serde(default)]
    pub language: Option<String>,
    /// How the source ranks that language among the others. The original
    /// ranks highest.
    #[serde(default)]
    pub language_preference: Option<i64>,
    /// Segmented protocols (HLS/DASH) cannot be fetched with a plain ranged
    /// GET, so they are handed back to the external engine.
    pub needs_engine_download: bool,
    /// Not sent to the UI: the direct stream URL and the headers required to
    /// fetch it. Kept server-side so URLs never round-trip through the webview.
    #[serde(skip)]
    pub url: Option<String>,
    #[serde(skip)]
    pub http_headers: Vec<(String, String)>,
}

impl MediaFormat {
    pub fn best_known_size(&self) -> Option<u64> {
        self.filesize.or(self.filesize_approx)
    }

    /// Frame area, used to rank formats. Sources frequently report only one
    /// dimension; treating that as zero would sort such a format below every
    /// other one, so the missing side is estimated at 16:9.
    pub fn pixels(&self) -> u64 {
        match (self.width, self.height) {
            (Some(w), Some(h)) => u64::from(w) * u64::from(h),
            (None, Some(h)) => u64::from(h) * u64::from(h) * 16 / 9,
            (Some(w), None) => u64::from(w) * u64::from(w) * 9 / 16,
            (None, None) => 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaMetadata {
    pub url: String,
    pub canonical_url: String,
    pub platform: PlatformId,
    pub platform_label: String,
    pub provider_id: String,
    pub media_kind: MediaKind,
    pub title: String,
    pub creator: Option<String>,
    pub description: Option<String>,
    pub thumbnail_url: Option<String>,
    pub duration_sec: Option<f64>,
    pub view_count: Option<u64>,
    pub like_count: Option<u64>,
    pub upload_date: Option<String>,
    pub is_live: bool,
    pub formats: Vec<MediaFormat>,
    pub entry_count: Option<u32>,
    pub watermark_support: WatermarkSupport,
    /// Whether this link can hand over just a slice of itself, decided from the
    /// protocol of the streams that would actually be fetched. Sent to the
    /// interface so the editor can promise a ranged fetch without keeping its
    /// own list of which sites allow one -- a list that would start lying the
    /// day a site changed how it delivers.
    pub range_fetchable: bool,
    pub warnings: Vec<String>,
    /// Every item of a carousel, gallery or album, in the source's order. The
    /// fields above describe the first one, which is what the link downloads
    /// as a whole; a request names any other by its position. Not sent to the
    /// UI, for the same reason stream addresses are not; the interface gets
    /// `items` instead.
    #[serde(skip)]
    pub entries: Vec<MediaMetadata>,
    /// The songs of an album or playlist, for the interface to list and pick
    /// from. Empty for everything else.
    #[serde(default)]
    pub tracks: Vec<TrackSummary>,
    /// The items of a carousel or gallery, for the interface to show and pick
    /// from: what `entries` holds, without the streams. Empty for a single
    /// item, and for an album, whose songs are `tracks`.
    ///
    /// Defaulted because the interface sends metadata back to have a plan
    /// summarised, and that copy need not carry it.
    #[serde(default)]
    pub items: Vec<GalleryItem>,
    /// What a song is, from the service it was shared from. Written into the
    /// finished file as its tags. Shown to the interface as `song`, and never
    /// taken back from it.
    #[serde(skip_deserializing, rename = "song", skip_serializing_if = "Option::is_none")]
    pub music: Option<MusicTags>,
    /// A playlist or a channel, read as a list of links. `formats` is empty:
    /// nothing is known of an item until its own download reads it, so the
    /// choices made here are made for the whole list.
    #[serde(default)]
    pub listing: bool,
    /// The list a link to one video also names, for the interface to offer.
    #[serde(default)]
    pub list_url: Option<String>,
    /// The subtitles it offers.
    #[serde(default)]
    pub subtitles: Vec<SubtitleTrack>,
    /// What the source says of it for the finished file to carry. The
    /// interface hears only how many chapters there are, which decides whether
    /// a split by chapters is offered.
    #[serde(skip_deserializing, rename = "chapterCount", serialize_with = "chapter_count")]
    pub file_tags: FileTags,
}

fn chapter_count<S: serde::Serializer>(tags: &FileTags, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_u32(tags.chapters.len() as u32)
}

/// A recording's credits and chapters, as the source gives them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FileTags {
    pub artist: Option<String>,
    pub album: Option<String>,
    /// The song's own name, where the title is that of the upload.
    pub track: Option<String>,
    pub chapters: Vec<Chapter>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chapter {
    pub start_sec: f64,
    pub end_sec: f64,
    pub title: String,
}

impl MediaMetadata {
    /// The page the streams were read from, which is what the engine is
    /// pointed at when it does the downloading. For a song shared from a music
    /// service that is where its recording was found, not the link itself.
    pub fn stream_page(&self) -> &str {
        self.music
            .as_ref()
            .and_then(|music| music.stream_page.as_deref())
            .unwrap_or(&self.canonical_url)
    }
}

/// One language of subtitles a video offers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleTrack {
    /// The source's own code, which is how the engine is asked for it.
    pub language: String,
    pub name: Option<String>,
    /// Speech recognition or machine translation rather than a person.
    pub automatic: bool,
    /// Set when a page named the file: the app fetches it, not the engine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// One song of an album or playlist, as the interface lists it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackSummary {
    /// 1-based, the same position a download request names it by.
    pub position: u32,
    pub title: String,
    pub artists: String,
    pub duration_sec: Option<f64>,
    /// Its own address, for an item that has one.
    #[serde(default)]
    pub url: Option<String>,
}

/// A link the app has met before. See `commands::find_downloaded`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownLink {
    pub url: String,
    /// Waiting or running right now, rather than finished.
    pub queued: bool,
    /// The finished file, which is still there.
    pub file_path: Option<String>,
    pub downloaded_at: Option<i64>,
}

/// One item of a carousel or gallery, as the interface shows it to be picked
/// from. Made from `entries` by `providers::gallery`, in the same order, so the
/// grid and a download can never disagree about which picture position 3 is.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GalleryItem {
    /// 1-based, the same position a download request names it by.
    pub position: u32,
    /// A photo, a video, or a song of a set -- so a video among photos can be
    /// told apart, and a photo left out where only sound is asked for. Never
    /// `Gallery`.
    pub kind: MediaKind,
    /// A picture of it for the grid, fetched through `get_thumbnail` like any
    /// other: a small rendition where the source lists one, otherwise the same
    /// picture the item itself previews with.
    pub thumbnail_url: Option<String>,
    pub duration_sec: Option<f64>,
}

/// A song as the music service describes it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MusicTags {
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    /// `YYYY` or `YYYY-MM-DD`, as the service gives it.
    pub release_date: Option<String>,
    pub duration_sec: Option<f64>,
    pub cover_url: Option<String>,
    pub isrc: Option<String>,
    /// The record label.
    pub label: Option<String>,
    /// The song's own page on the service.
    pub page_url: String,
    /// The album or playlist it was queued from, which names its folder.
    pub collection: Option<String>,
    /// Where its recording was found. `None` until it has been looked for.
    pub stream_page: Option<String>,
    /// The recording at `stream_page`, as the search described it.
    pub matched: Option<SongCandidate>,
    /// Other recordings the search turned up, best first, to pick from when
    /// the match is wrong.
    pub candidates: Vec<SongCandidate>,
    /// Looked for, and nothing good enough was found.
    pub not_found: bool,
}

/// A recording on YouTube that may be a song.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongCandidate {
    pub url: String,
    pub video_id: String,
    pub title: String,
    pub artists: String,
    pub album: Option<String>,
    pub duration_sec: Option<f64>,
    pub thumbnail_url: Option<String>,
    pub kind: CandidateKind,
    pub confidence: MatchConfidence,
}

/// What YouTube Music files a result as: the song itself, as the label
/// published it, or an upload of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CandidateKind {
    #[default]
    Song,
    Video,
}

/// How sure the app is that a recording is the song.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MatchConfidence {
    /// Best of what was found, but nothing vouches for it.
    #[default]
    Guess,
    /// The same name, artist and length.
    Likely,
    /// Found by the song's ISRC, or the same album as well.
    Exact,
    /// Chosen by the user.
    Picked,
}

impl MusicTags {
    pub fn artist_line(&self) -> String {
        self.artists.join(", ")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DownloadMode {
    Video,
    Audio,
    Image,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum QualityPreference {
    /// Highest resolution available, merging separate streams if needed.
    #[default]
    Best,
    /// Highest quality that does not require a merge, when one exists.
    Auto,
    MaxHeight { height: u32 },
    AudioBitrate { kbps: u32 },
}


#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WatermarkPreference {
    Any,
    CleanOnly,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadRequest {
    pub url: String,
    pub mode: DownloadMode,
    pub quality: QualityPreference,
    pub video_format_id: Option<String>,
    pub audio_format_id: Option<String>,
    pub container: Option<String>,
    pub watermark: WatermarkPreference,
    pub output_dir: Option<String>,
    pub title: Option<String>,
    pub thumbnail_url: Option<String>,
    pub platform: Option<PlatformId>,
    /// 1-based position of one item of a carousel or gallery. `None` means the
    /// link as a whole, which for a gallery is its first item.
    #[serde(default)]
    pub entry: Option<u32>,
    /// The language of the sound track to take, where there are several.
    /// `None` takes the original.
    #[serde(default)]
    pub audio_language: Option<String>,
    /// The list it was queued from, which names the folder it lands in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection: Option<String>,
    /// The subtitles to fetch with a video. `None` fetches none. A language a
    /// video does not have is passed over, which is how one choice can cover a
    /// whole list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle_language: Option<String>,
    /// Subtitles picked from a subtitle site, fetched in place of the video's
    /// own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_subtitle: Option<ExternalSubtitle>,
    /// Write them into the video rather than beside it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub embed_subtitles: bool,
    /// The subtitles and not the video: one file, named as the video would be.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub subtitles_only: bool,
    /// Also write each chapter as a file of its own, in a folder beside it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub split_chapters: bool,
    /// The page and headers a link was found with, when the browser extension
    /// handed it over. `None` for everything typed or pasted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceContext>,
    /// How many connections this download may split a file over. `None` is
    /// automatic: a few, and more only while they make it faster, up to the
    /// setting. `Some(1)` keeps it to one; any other number is used as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connections: Option<u32>,
}

/// Where a link came from when the browser extension handed it over: the tab
/// it was playing in, and what the browser sent when it fetched it.
///
/// A stream a page plays is often served only to a request that names that
/// page, from a script on that page's site, in that browser. Read with none of
/// it, the same address answers 403, so analysis and download both send it
/// along. Kept on the request rather than with an analysis because a queued,
/// restored or retried download analyses its link again.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SourceContext {
    #[serde(default)]
    pub page_url: Option<String>,
    #[serde(default)]
    pub referer: Option<String>,
    #[serde(default)]
    pub origin: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
    /// What the page's player was answered, where its playlists cannot be
    /// asked for again. See [`crate::providers::captured`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub playlists: Vec<CapturedPlaylist>,
    /// The file the browser itself was showing when a post was picked from a
    /// page: the picture, or the video it played. Taken when the post cannot
    /// be read or downloaded, with the headers above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_url: Option<String>,
    /// Subtitles the page's player loaded, as the browser read them. Their
    /// addresses may answer the player alone, so the text is the copy used.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subtitles: Vec<CapturedSubtitle>,
}

/// One subtitle track as the browser loaded it for the page.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CapturedSubtitle {
    pub url: String,
    /// WebVTT.
    pub text: String,
    /// The track's `srclang`, unchecked.
    #[serde(default)]
    pub lang: String,
    #[serde(default)]
    pub label: String,
}

/// One playlist as the browser received it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CapturedPlaylist {
    pub url: String,
    pub text: String,
}

impl SourceContext {
    /// The request headers this stands for: `Referer` (the one the browser
    /// sent, else the page), `Origin` and `User-Agent`.
    ///
    /// A value with a control character in it is left out rather than sent.
    /// The extension's values were checked once on the way in, but this
    /// context is also read back from the queue and from history, and a line
    /// break in a header is a second header.
    pub fn headers(&self) -> Vec<(String, String)> {
        let usable = |value: &Option<String>| {
            value
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty() && !value.chars().any(char::is_control))
                .map(str::to_string)
        };

        let mut headers = Vec::new();
        if let Some(referer) = usable(&self.referer).or_else(|| usable(&self.page_url)) {
            headers.push(("Referer".to_string(), referer));
        }
        if let Some(origin) = usable(&self.origin) {
            headers.push(("Origin".to_string(), origin));
        }
        if let Some(agent) = usable(&self.user_agent) {
            headers.push(("User-Agent".to_string(), agent));
        }
        headers
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DownloadStatus {
    Queued,
    Preparing,
    Downloading,
    /// Merging or converting -- work is happening but no bytes are arriving.
    Processing,
    Paused,
    Completed,
    Failed,
    Canceled,
}

impl DownloadStatus {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Canceled)
    }

    pub fn is_active(self) -> bool {
        matches!(self, Self::Preparing | Self::Downloading | Self::Processing)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DownloadStage {
    Waiting,
    Resolving,
    Video,
    Audio,
    Image,
    Merging,
    Converting,
    Finalizing,
    Done,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    pub received_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: Option<f64>,
    pub speed_bps: f64,
    pub eta_sec: Option<f64>,
    pub stage: DownloadStage,
    pub stage_index: u32,
    pub stage_count: u32,
    pub resumable: bool,
    /// The pieces of the file being fetched, for a transfer split over
    /// several connections (`downloader::segmented`), in file order. Empty for
    /// anything fetched over one connection or by the engine. Byte offsets are
    /// into the stream of the current stage, not into the finished file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub segments: Vec<SegmentProgress>,
    /// How many pieces of a fragmented stream (HLS, DASH) the engine fetches
    /// at once. `None` for anything else, whose connections `segments` shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fragments_at_once: Option<u32>,
    /// The line is down and the download is waiting for it: when it tries
    /// again, in milliseconds since the epoch. `None` while it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_for_network: Option<i64>,
    /// The wait above is for Wi-Fi rather than for any line at all: the phone
    /// is on mobile data and was asked not to download over it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waiting_for_wifi: bool,
    /// The title and picture the analysis found, sent once so that a task
    /// added without a title is not named after its address until it ends.
    #[serde(skip)]
    pub named: Option<(String, Option<String>)>,
}

/// One piece of a split transfer: `[start, end)` of the stream, of which the
/// first `received` bytes are on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SegmentProgress {
    pub start: u64,
    pub end: u64,
    pub received: u64,
    /// A connection is filling it right now.
    pub active: bool,
}

impl Default for DownloadProgress {
    fn default() -> Self {
        Self {
            received_bytes: 0,
            total_bytes: None,
            percent: None,
            speed_bps: 0.0,
            eta_sec: None,
            stage: DownloadStage::Waiting,
            stage_index: 1,
            stage_count: 1,
            resumable: false,
            segments: Vec::new(),
            fragments_at_once: None,
            waiting_for_network: None,
            waiting_for_wifi: false,
            named: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppErrorInfo {
    pub code: String,
    pub title: String,
    pub message: String,
    pub technical: Option<String>,
    pub retryable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadTask {
    pub id: String,
    pub url: String,
    pub title: String,
    pub platform: PlatformId,
    pub thumbnail_url: Option<String>,
    pub status: DownloadStatus,
    pub progress: DownloadProgress,
    pub format_label: String,
    pub output_path: Option<String>,
    pub error: Option<AppErrorInfo>,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub completed_at: Option<i64>,
    pub attempt: u32,
    pub request: DownloadRequest,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub platform: PlatformId,
    pub thumbnail_url: Option<String>,
    pub file_path: String,
    pub file_exists: bool,
    pub container: String,
    pub quality_label: String,
    pub file_size: Option<u64>,
    pub created_at: i64,
    pub status: String,
    pub request: Option<DownloadRequest>,
}

/// How far back a clearing of the history reaches. The windows are rolling --
/// the last 24 hours, the last 7 days -- measured back from now on the same
/// clock (`util::now_ms`) that stamped each entry's `created_at` when its
/// download finished, so the cut and the stamps can never disagree. A calendar
/// "today" would need the user's time zone, which the backend does not keep,
/// and is not what was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HistoryRange {
    Day,
    Week,
    All,
}

impl HistoryRange {
    const HOUR_MS: i64 = 3_600_000;

    /// The earliest `created_at` inside the range, or `None` for all of it.
    /// An entry stamped exactly at the cutoff belongs to the range, and one
    /// stamped in the future (the clock went back) counts as recent.
    pub fn cutoff(self, now_ms: i64) -> Option<i64> {
        match self {
            Self::Day => Some(now_ms - 24 * Self::HOUR_MS),
            Self::Week => Some(now_ms - 7 * 24 * Self::HOUR_MS),
            Self::All => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolKind {
    Engine,
    Ffmpeg,
    /// A JavaScript engine, which the download engine needs to read the formats
    /// a signed-in YouTube request is answered with.
    ///
    /// It does not exist on Android: the APK carries QuickJS, and nothing an
    /// app downloads there would be allowed to run. The variant is compiled out
    /// rather than merely ignored so that build cannot name it at all.
    #[cfg(not(target_os = "android"))]
    JsRuntime,
}

impl ToolKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Engine => "engine",
            Self::Ffmpeg => "ffmpeg",
            #[cfg(not(target_os = "android"))]
            Self::JsRuntime => "jsRuntime",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolSource {
    Bundled,
    Managed,
    System,
    Custom,
    Missing,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolStatus {
    pub name: ToolKind,
    pub available: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    pub source: ToolSource,
}

impl ToolStatus {
    pub fn missing(name: ToolKind) -> Self {
        Self {
            name,
            available: false,
            path: None,
            version: None,
            source: ToolSource::Missing,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolsState {
    pub engine: ToolStatus,
    pub ffmpeg: ToolStatus,
    #[cfg(not(target_os = "android"))]
    pub js_runtime: ToolStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolInstallProgress {
    pub tool: ToolKind,
    pub received_bytes: u64,
    pub total_bytes: Option<u64>,
    pub stage: String,
}

/// What asking for a newer release of a tool found. Asking downloads nothing;
/// the interface installs only when the answer is that one exists.
///
/// `up_to_date` is true only when the app knows it. A version it cannot read,
/// or a copy it cannot compare with the release -- a Node found on PATH where
/// the release is Deno's -- answers false, which leads to the same install the
/// button always started.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolUpdateCheck {
    pub tool: ToolKind,
    pub installed: Option<String>,
    /// The newest release's version, or for FFmpeg, which publishes no version
    /// numbers, the day its current build went up.
    pub latest: Option<String>,
    pub up_to_date: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheStats {
    pub thumbnail_count: u64,
    pub thumbnail_bytes: u64,
    pub metadata_count: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsSnapshot {
    pub app_version: String,
    pub os: String,
    pub engine: ToolStatus,
    pub ffmpeg: ToolStatus,
    #[cfg(not(target_os = "android"))]
    pub js_runtime: ToolStatus,
    pub download_dir: String,
    pub db_path: String,
    pub log_path: String,
    pub active_downloads: u32,
    pub queued_downloads: u32,
}

/// What the Connection section shows, and everything the app knows about the
/// browser link without decrypting anything.
///
/// `supported` and `storeListed` are separate on purpose: the first says this
/// build can host a link at all, the second that there is a published extension
/// to point the user at. The section shows whenever the first holds; the second
/// decides whether it offers the listing or says it is on its way, so it never
/// offers a button that leads to a listing that does not exist.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeStatus {
    pub supported: bool,
    pub store_listed: bool,
    pub enabled: bool,
    /// Whether the browsers on this machine can still start our helper. False
    /// means the registry values are gone or name something else, which calls
    /// for Repair rather than for installing the extension again.
    pub registered: bool,
    pub connected: bool,
    pub browser: Option<String>,
    pub profile_label: Option<String>,
    pub account_hint: Option<String>,
    pub extension_version: Option<String>,
    pub last_push_at: Option<i64>,
    /// YouTube's session, which is what this field has always described.
    pub session: crate::bridge::SessionState,
    /// TikTok's, lent by the extension's own switch for it. The account hint
    /// above stays YouTube's alone.
    pub tiktok_session: crate::bridge::SessionState,
    pub tiktok_last_push_at: Option<i64>,
    /// Reddit's and X's, lent by switches of their own as TikTok's is.
    pub reddit_session: crate::bridge::SessionState,
    pub x_session: crate::bridge::SessionState,
    pub threads_session: crate::bridge::SessionState,
    /// The one other site İndir last lent a sign-in for: `fresh` for an hour
    /// after the press, `none` otherwise.
    pub other_session: crate::bridge::SessionState,
    /// Which site that is, while it is fresh.
    pub other_domain: Option<String>,
    pub host_path: Option<String>,
    pub app_version: String,
    pub extension_id: String,
}

/// Payload for the `download://progress` event.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressEvent {
    pub id: String,
    pub status: DownloadStatus,
    pub progress: DownloadProgress,
    pub output_path: Option<String>,
    pub error: Option<AppErrorInfo>,
}

// -- conversion ------------------------------------------------------------

/// What a conversion target produces: a film, a sound, an animated GIF or a
/// single picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConvertKind {
    Video,
    Audio,
    Gif,
    Image,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConvertStatus {
    Queued,
    Running,
    Completed,
    Failed,
    Canceled,
}

impl ConvertStatus {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Canceled)
    }
}

/// One entry in the list of formats the converter accepts as a target. The
/// label is not here on purpose: the UI names formats from its own dictionary,
/// and this list exists so the two sides cannot disagree about what is offered.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertFormatInfo {
    pub id: String,
    pub kind: ConvertKind,
    /// Whether a quality or a bitrate can be chosen for it. A lossless format,
    /// or one with a single rate, has nothing to choose, and nothing is offered.
    pub tunable: bool,
}

/// What a local file actually contains, read before anything is offered for it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaProbe {
    pub path: String,
    pub file_name: String,
    /// Extension of the source file, lowercased.
    pub container: String,
    pub size_bytes: u64,
    pub duration_sec: Option<f64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    /// The shape of one stored pixel. A frame stored 720x576 with a 64:45 pixel
    /// is a 16:9 picture, so anything that measures the picture rather than the
    /// file has to square the pixels first. `None` when the probe could not say,
    /// which is read as square.
    pub pixel_aspect: Option<f64>,
    /// The video stream's own duration, which is not always the container's: a
    /// file can carry 26 seconds of audio over 20 seconds of picture, and a
    /// filmstrip cut to the container's length ends in black cells.
    pub video_duration_sec: Option<f64>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub audio_bitrate_kbps: Option<f64>,
    pub has_video: bool,
    pub has_audio: bool,
    /// A single picture rather than a film: a photo, or a GIF of one frame.
    #[serde(default)]
    pub still: bool,
}

/// What a conversion may do to the picture.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConvertQuality {
    /// Leave it as it is: repackage whenever the target can hold the source,
    /// and encode losslessly, or as near to it as the format goes, when it
    /// cannot.
    Original,
    High,
    #[default]
    Balanced,
    Small,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertOptions {
    pub target_format: String,
    /// Where the result is written. `None` means "beside the source file".
    pub output_dir: Option<String>,
    pub quality: ConvertQuality,
    /// Downscale cap for a video, in pixels of height. `None` keeps the source
    /// resolution.
    pub max_height: Option<u32>,
    /// Downscale cap for a GIF or a picture, in pixels of its longer side.
    /// `None` keeps the source size.
    #[serde(default)]
    pub max_side: Option<u32>,
    /// Frame rate for a video or a GIF. `None` keeps the source's.
    #[serde(default)]
    pub fps: Option<f64>,
    /// Audio bitrate in kbps. `None` derives one from the source.
    pub audio_bitrate_kbps: Option<u32>,
    /// The most a converted video may weigh, in megabytes. The bitrate and the
    /// frame are worked out from it, in place of a quality. `None`: no limit.
    #[serde(default)]
    pub target_size_mb: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertRequest {
    pub input_paths: Vec<String>,
    pub options: ConvertOptions,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertJob {
    pub id: String,
    pub input_path: String,
    pub input_name: String,
    pub input_size_bytes: u64,
    pub output_path: Option<String>,
    pub output_size_bytes: Option<u64>,
    pub kind: ConvertKind,
    pub status: ConvertStatus,
    /// 0..100 while running. `None` when the duration could not be read, which
    /// is what the UI turns into an indeterminate bar.
    pub percent: Option<f64>,
    pub duration_sec: Option<f64>,
    /// True when the file was repackaged rather than re-encoded.
    pub stream_copied: bool,
    pub error: Option<AppErrorInfo>,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub completed_at: Option<i64>,
    pub options: ConvertOptions,
}

// -- trimming ---------------------------------------------------------------

/// The root of every other export decision, and the one thing that cannot be
/// had both ways.
///
/// A stream copy is seconds rather than minutes and leaves the picture
/// bit-for-bit the original, but a copied video stream can only begin at a
/// keyframe, and nothing about the frame -- its shape, its rate, its size, its
/// codec -- can change along the way. Everything the editor offers beyond
/// where the cuts fall and whether the sound comes along is therefore a reason
/// to leave this mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExportMode {
    #[default]
    Lossless,
    Reencode,
}

/// One kept piece of the source, in seconds from its start.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditSegment {
    pub start_sec: f64,
    pub end_sec: f64,
}

impl EditSegment {
    pub fn length(&self) -> f64 {
        self.end_sec - self.start_sec
    }
}

/// The shape of the exported frame.
///
/// `Source` is not a ratio but the absence of one: the frame is left exactly as
/// it was found, which is the only value a lossless export can carry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AspectRatio {
    #[default]
    #[serde(rename = "source")]
    Source,
    #[serde(rename = "16:9")]
    Widescreen,
    #[serde(rename = "9:16")]
    Portrait,
    #[serde(rename = "16:10")]
    Tall,
    #[serde(rename = "4:3")]
    Classic,
    #[serde(rename = "1:1")]
    Square,
}

impl AspectRatio {
    /// Width and height as whole numbers, so the ratio the button names is the
    /// ratio the file gets. Deriving the size inside a crop expression instead
    /// gives an even but inexact frame -- 202x360 is 0.5611, not 0.5625.
    pub fn parts(self) -> Option<(u32, u32)> {
        match self {
            AspectRatio::Source => None,
            AspectRatio::Widescreen => Some((16, 9)),
            AspectRatio::Portrait => Some((9, 16)),
            AspectRatio::Tall => Some((16, 10)),
            AspectRatio::Classic => Some((4, 3)),
            AspectRatio::Square => Some((1, 1)),
        }
    }
}

/// What happens to a frame that is not the shape it is being poured into.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FrameFit {
    /// Fill the frame and lose the edges.
    #[default]
    Fill,
    /// Keep all of it and put black where it does not reach.
    Fit,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VideoCodec {
    #[default]
    H264,
    H265,
    Vp9,
    Av1,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AudioCodec {
    #[default]
    Aac,
    Opus,
    Mp3,
    Flac,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExportQuality {
    Maximum,
    High,
    #[default]
    Balanced,
    Small,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportOptions {
    pub mode: ExportMode,
    /// Target container, lowercased and without the dot.
    pub container: String,
    pub video_codec: VideoCodec,
    pub quality: ExportQuality,
    /// An average to aim for, in kilobits a second, in place of `quality`.
    ///
    /// `None` is the ordinary case and asks the encoder for a constant quality,
    /// which spends bits where the picture needs them and makes no promise
    /// about size. A number is that promise instead: the file comes out near
    /// `length x rate` whatever is in it. A copy re-encodes nothing and so has
    /// no rate to set; it ignores this. Absent from what an older interface
    /// sends, which is why it has a default.
    #[serde(default)]
    pub video_bitrate_kbps: Option<u32>,
    /// `None` keeps the source's rate.
    pub fps: Option<f64>,
    /// Cap in pixels of height. `None` keeps the source's resolution.
    pub max_height: Option<u32>,
    pub aspect: AspectRatio,
    pub fit: FrameFit,
    /// Drop the audio entirely rather than encode it -- or copy it, which
    /// makes this the one audio setting a lossless export can honour.
    pub mute: bool,
    pub audio_codec: AudioCodec,
    pub audio_bitrate_kbps: Option<u32>,
    /// Linear gain on the sound: 1 leaves it alone, 0 keeps a silent track --
    /// which is not the same as `mute`, since a player that expects sound still
    /// finds some -- and 2 is the most on offer. Defaults to 1 for an interface
    /// that does not send it.
    #[serde(default = "unity_gain")]
    pub volume: f64,
    /// Map an HDR source down to Rec. 709 instead of letting it wash out.
    pub tone_map_sdr: bool,
    pub hardware: bool,
    /// A sound laid under the picture: the first audio track of another file,
    /// from its beginning, starting with the export's first frame and cut off
    /// at its last. It plays straight across the joins, because it is the
    /// export's sound rather than the source's. `mute` drops the source's own
    /// and leaves this one, which is how a sound replaces the original rather
    /// than playing over it. `None`, and absent from an older interface, adds
    /// nothing.
    #[serde(default)]
    pub sound_path: Option<String>,
    /// Linear gain on that sound, on the same scale as `volume`.
    #[serde(default = "unity_gain")]
    pub sound_volume: f64,
    /// Seconds the sound rises from silence at the start of the export, and
    /// falls to it at the end. Only a sound-only export applies them.
    #[serde(default)]
    pub fade_in_sec: f64,
    #[serde(default)]
    pub fade_out_sec: f64,
    /// Even the loudness out to a steady level (EBU R128, -16 LUFS), for a
    /// recording that is quiet in one place and loud in another. Sound-only
    /// exports only.
    #[serde(default)]
    pub normalize: bool,
}

fn unity_gain() -> f64 {
    1.0
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            mode: ExportMode::Lossless,
            container: "mp4".into(),
            video_codec: VideoCodec::H264,
            quality: ExportQuality::Balanced,
            video_bitrate_kbps: None,
            fps: None,
            max_height: None,
            aspect: AspectRatio::Source,
            fit: FrameFit::Fill,
            mute: false,
            audio_codec: AudioCodec::Aac,
            audio_bitrate_kbps: Some(192),
            volume: unity_gain(),
            tone_map_sdr: false,
            hardware: false,
            sound_path: None,
            sound_volume: unity_gain(),
            fade_in_sec: 0.0,
            fade_out_sec: 0.0,
            normalize: false,
        }
    }
}

impl ExportOptions {
    /// The gain the sound actually gets, or `None` when it is left alone.
    ///
    /// Asked in one place so that the two sides of the same question cannot
    /// drift apart: a copy refuses exactly the volumes a re-encode would apply.
    /// Anything within half a percent of unity is unity -- a slider that comes
    /// to rest at 0.999 has not been asked to change anything, and a pass
    /// through the audio filter for it would be a re-encode for nothing. A gain
    /// that is not a number is treated the same way rather than handed to
    /// FFmpeg, which would refuse the whole graph over it.
    pub fn gain(&self) -> Option<f64> {
        gain_of(self.volume)
    }

    /// The gain the added sound gets, by the same rule as [`Self::gain`].
    pub fn sound_gain(&self) -> Option<f64> {
        gain_of(self.sound_volume)
    }
}

fn gain_of(volume: f64) -> Option<f64> {
    if !volume.is_finite() || (volume - 1.0).abs() <= 0.005 {
        return None;
    }
    Some(volume.clamp(0.0, 2.0))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportRequest {
    pub input_path: String,
    /// In order and non-overlapping. They are joined into one file.
    pub segments: Vec<EditSegment>,
    pub options: ExportOptions,
    /// Where the result is written. `None` means beside the source file --
    /// unless the source is one of the app's own files, which is every source
    /// on a phone (private copies) and, on the desktop, a clip fetched from a
    /// link into the app's temporary folder. Those go to the download folder
    /// instead; see `export::export_dir` and the `export_default_dir` command.
    pub output_dir: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExportStatus {
    #[default]
    Idle,
    Running,
    Completed,
    Failed,
    Canceled,
}

impl ExportStatus {
    pub fn is_active(self) -> bool {
        matches!(self, Self::Running)
    }
}

/// Everything the editor knows about the export it last asked for. There is
/// only ever one, so this is a state rather than a list.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportState {
    pub status: ExportStatus,
    /// 0..100 while running. `None` once it is not.
    pub percent: Option<f64>,
    pub output_path: Option<String>,
    pub error: Option<AppErrorInfo>,
}

/// Bringing a link into the editor.
///
/// The marks are optional because the two answers this carries are different
/// requests: a source that can hand over a slice is asked for one, and a source
/// that cannot is fetched whole and cut afterwards.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RangeFetchRequest {
    pub url: String,
    /// Both are set together or not at all; neither alone means anything.
    pub start_sec: Option<f64>,
    pub end_sec: Option<f64>,
    /// Cap the rendition's height, so a 4K source does not land as a 4K file
    /// on a screen that is about to re-encode it anyway.
    pub max_height: Option<u32>,
    /// Re-encode at the cuts so the fetch begins on the frame that was asked
    /// for. Roughly twice the time; without it the fetch starts at the keyframe
    /// at or before the mark, which the editor tidies up afterwards anyway.
    pub exact: bool,
    /// `None` means the app's own temporary folder, which the editor opens.
    pub output_dir: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FetchStatus {
    #[default]
    Idle,
    /// Reading the link. On a site that hides its streams behind a challenge
    /// this is most of the wait, and it reports no progress at all.
    Resolving,
    Fetching,
    Completed,
    Failed,
    Canceled,
}

impl FetchStatus {
    /// Reading the link counts: it is a network wait that Android would
    /// freeze in the background exactly as it would the transfer after it.
    pub fn is_active(self) -> bool {
        matches!(self, Self::Resolving | Self::Fetching)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchState {
    pub status: FetchStatus,
    /// `None` is not zero. A ranged fetch goes through FFmpeg, which reports
    /// nothing the engine passes on until it is over, and a bar sitting at zero
    /// for a minute is a lie that a plain spinner would not tell.
    pub percent: Option<f64>,
    pub received_bytes: u64,
    pub title: Option<String>,
    pub output_path: Option<String>,
    pub error: Option<AppErrorInfo>,
}

/// What the timeline needs drawn for it. Both kinds are read by FFmpeg rather
/// than by the window: the picture element cannot be asked for a frame it is
/// not showing, and it cannot be asked for the audio at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TimelineKind {
    Waveform,
    Filmstrip,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineRequest {
    pub path: String,
    pub kind: TimelineKind,
    /// The window to read. `None` for both means the whole file.
    pub start_sec: Option<f64>,
    pub length_sec: Option<f64>,
    /// Buckets for a waveform, cells for a filmstrip.
    pub count: u32,
    /// Filmstrip only: the height of one cell, in device pixels.
    pub cell_height: Option<u32>,
    /// Echoed back untouched, so a slower answer cannot paint over a newer one.
    pub token: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaveformData {
    pub buckets: u32,
    pub start_sec: f64,
    pub length_sec: f64,
    /// Base64 of `2 * buckets` bytes: the lowest and highest sample of each
    /// bucket, interleaved, with 128 as silence. The same figures as a JSON
    /// array of floats cost nine times as much to send.
    pub peaks: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilmstripData {
    /// Cells in the whole strip, which is `chunk_frames * chunks.len()`.
    pub frames: u32,
    pub chunk_frames: u32,
    pub cell_width: u32,
    pub cell_height: u32,
    pub start_sec: f64,
    pub length_sec: f64,
    /// Tiled sprites, in order, each holding `chunk_frames` cells. They are
    /// published as they land so the strip fills from the left, which says
    /// more about how far the work has got than a percentage would.
    pub chunks: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineState {
    pub path: Option<String>,
    pub token: u64,
    pub working: bool,
    pub waveform: Option<WaveformData>,
    pub filmstrip: Option<FilmstripData>,
    pub error: Option<AppErrorInfo>,
}

/// Payload for the `convert://progress` event.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertProgressEvent {
    pub id: String,
    pub status: ConvertStatus,
    pub percent: Option<f64>,
    pub output_path: Option<String>,
    pub output_size_bytes: Option<u64>,
    pub stream_copied: bool,
    pub error: Option<AppErrorInfo>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_from_before_the_extension_still_reads_and_writes_the_same() {
        let text = r#"{"url":"https://a.example/v","mode":"video","quality":{"type":"best"},
            "videoFormatId":null,"audioFormatId":null,"container":null,"watermark":"any",
            "outputDir":null,"title":null,"thumbnailUrl":null,"platform":null}"#;
        let request: DownloadRequest = serde_json::from_str(text).unwrap();
        assert_eq!(request.source, None);
        // Absent rather than null, so a stored queue row is unchanged by it.
        let written = serde_json::to_string(&request).unwrap();
        assert!(!written.contains("source"), "{written}");
    }

    #[test]
    fn the_referer_falls_back_to_the_page_and_a_broken_value_is_left_out() {
        let source = SourceContext {
            page_url: Some("https://site.example/watch/5".into()),
            referer: None,
            origin: Some("https://player.example".into()),
            user_agent: Some("Mozilla/5.0".into()),
            ..SourceContext::default()
        };
        assert_eq!(
            source.headers(),
            vec![
                ("Referer".to_string(), "https://site.example/watch/5".to_string()),
                ("Origin".to_string(), "https://player.example".to_string()),
                ("User-Agent".to_string(), "Mozilla/5.0".to_string()),
            ]
        );

        let source = SourceContext {
            page_url: Some("https://site.example/watch/5".into()),
            referer: Some("https://player.example/".into()),
            origin: Some("https://player.example\r\nCookie: x".into()),
            user_agent: Some("  ".into()),
            ..SourceContext::default()
        };
        assert_eq!(
            source.headers(),
            vec![("Referer".to_string(), "https://player.example/".to_string())]
        );
        assert!(SourceContext::default().headers().is_empty());
    }

    /// The interface hands metadata back to have a plan summarised, and a copy
    /// made before galleries listed their items -- or one that leaves them out
    /// -- must still read.
    #[test]
    fn media_metadata_from_the_interface_reads_without_items() {
        let mut written = serde_json::to_value(crate::providers::tests_support::blank()).unwrap();
        assert!(written.as_object_mut().unwrap().remove("items").is_some());
        let read: MediaMetadata = serde_json::from_value(written).unwrap();
        assert!(read.items.is_empty());

        let item = GalleryItem {
            position: 2,
            kind: MediaKind::Image,
            thumbnail_url: Some("https://cdn.test/b.jpg".into()),
            duration_sec: None,
        };
        let text = serde_json::to_string(&item).unwrap();
        for key in ["\"position\"", "\"thumbnailUrl\"", "\"durationSec\"", "\"kind\":\"image\""] {
            assert!(text.contains(key), "{key} missing from {text}");
        }
    }

    #[test]
    fn a_source_is_written_in_camel_case() {
        let source: SourceContext =
            serde_json::from_str(r#"{"pageUrl":"https://p.example/","userAgent":"UA"}"#).unwrap();
        assert_eq!(source.page_url.as_deref(), Some("https://p.example/"));
        assert_eq!(source.user_agent.as_deref(), Some("UA"));
        assert_eq!(source.referer, None);
    }

    #[test]
    fn a_history_range_reaches_back_a_day_a_week_or_all_the_way() {
        let now = 1_800_000_000_000;
        assert_eq!(HistoryRange::Day.cutoff(now), Some(now - 86_400_000));
        assert_eq!(HistoryRange::Week.cutoff(now), Some(now - 604_800_000));
        assert_eq!(HistoryRange::All.cutoff(now), None);
        // What the interface sends, and nothing else.
        for (text, range) in [
            ("\"day\"", HistoryRange::Day),
            ("\"week\"", HistoryRange::Week),
            ("\"all\"", HistoryRange::All),
        ] {
            assert_eq!(serde_json::from_str::<HistoryRange>(text).unwrap(), range);
        }
        assert!(serde_json::from_str::<HistoryRange>("\"month\"").is_err());
    }
}

/// The unpacked extension's folder, for the Connection page.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionFolder {
    pub path: String,
    pub version: Option<String>,
    /// The signed Firefox add-on beside the folder, when there is one.
    pub firefox_path: Option<String>,
}

/// A site subtitles are searched on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SubtitleSource {
    OpenSubtitles,
    Subdl,
}

/// Subtitles picked from a subtitle site for a download.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalSubtitle {
    pub source: SubtitleSource,
    /// OpenSubtitles' file id, or SubDL's path to the archive.
    pub id: String,
    pub language: String,
    /// The episode to take from an archive that holds a whole season.
    #[serde(default)]
    pub episode: Option<u32>,
}

/// What to search subtitles by.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleQuery {
    pub query: String,
    pub year: Option<u32>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    /// ISO 639-1, as `tr` or `en`.
    pub language: String,
}

/// One subtitle file a site offers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleHit {
    pub subtitle: ExternalSubtitle,
    /// The release it was timed to, which says whether it will line up.
    pub release: String,
    pub title: Option<String>,
    pub year: Option<u32>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub downloads: Option<u64>,
    /// Uploaded by someone the site vouches for.
    pub trusted: bool,
    /// Translated by a machine rather than a person.
    pub machine: bool,
    pub hearing_impaired: bool,
}

/// What every site that was asked found, and what each that failed said.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleSearch {
    pub hits: Vec<SubtitleHit>,
    pub failures: Vec<SubtitleFailure>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleFailure {
    pub source: SubtitleSource,
    pub message: String,
}
