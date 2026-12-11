//! User settings: shape, defaults and validation.
//!
//! Persisted as a single JSON blob in the `settings` table rather than one row
//! per key. The whole object is small, always read and written together, and
//! this keeps adding a field to a one-line change.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::{DownloadMode, QualityPreference};
use crate::downloader::schedule;
use crate::paths;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemePreference {
    Dark,
    Light,
    System,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UiStyle {
    #[default]
    Standard,
    HyperOs,
    OneUi,
}

/// The interface's accent, in both themes. The palettes are in globals.css;
/// the hex here, what Android tints notifications with, is the dark-theme
/// accent of src/theme/colours.json, which a test holds it to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AccentColor {
    #[default]
    Orange,
    Blue,
    Emerald,
    Violet,
    Rose,
    Cyan,
    Gray,
}

impl AccentColor {
    pub fn hex(self) -> &'static str {
        match self {
            Self::Orange => "#FF8A4C",
            Self::Blue => "#4DA6FF",
            Self::Emerald => "#34D399",
            Self::Violet => "#A78BFA",
            Self::Rose => "#FB7185",
            Self::Cyan => "#22D3EE",
            Self::Gray => "#A1A1AA",
        }
    }
}

/// The colours of the mark, in the app and, on Android, on the launcher, where
/// each is an activity alias (`LauncherIcons.kt`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppIcon {
    #[default]
    Default,
    Blue,
    Emerald,
    Violet,
    Rose,
    Cyan,
    Graphite,
}

impl AppIcon {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Blue => "blue",
            Self::Emerald => "emerald",
            Self::Violet => "violet",
            Self::Rose => "rose",
            Self::Cyan => "cyan",
            Self::Graphite => "graphite",
        }
    }
}

/// Where a song's lyrics go.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LyricsMode {
    Off,
    /// Into the file's own tags.
    #[default]
    Embed,
    /// As an `.lrc` file beside it, which players show line by line.
    File,
    Both,
}

impl LyricsMode {
    pub fn embeds(self) -> bool {
        matches!(self, Self::Embed | Self::Both)
    }

    pub fn writes_file(self) -> bool {
        matches!(self, Self::File | Self::Both)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HotkeyAction {
    PasteUrl,
    Download,
    OpenDownloads,
    OpenHistory,
    OpenSettings,
}

impl HotkeyAction {
    pub const ALL: [HotkeyAction; 5] = [
        Self::PasteUrl,
        Self::Download,
        Self::OpenDownloads,
        Self::OpenHistory,
        Self::OpenSettings,
    ];

    fn default_accelerator(self) -> &'static str {
        match self {
            Self::PasteUrl => "Ctrl+V",
            Self::Download => "Ctrl+Enter",
            Self::OpenDownloads => "Ctrl+Shift+D",
            Self::OpenHistory => "Ctrl+Shift+H",
            Self::OpenSettings => "Ctrl+,",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    // General
    pub start_with_windows: bool,
    pub minimize_to_tray: bool,
    pub close_to_tray: bool,
    pub clipboard_monitoring: bool,
    pub notifications_enabled: bool,
    pub notify_on_complete: bool,
    pub notify_on_error: bool,
    /// Promote ongoing Android downloads to HyperIsland / Android 16 Live Updates.
    #[serde(default = "default_true")]
    pub hyper_island: bool,
    /// Look for a newer build by itself: the desktop fetches and installs it,
    /// the phone offers it. Off, nothing happens until the user asks on the
    /// About page. `serde(default)` for the reason `browser_link_enabled` gives.
    #[serde(default = "default_true")]
    pub auto_update: bool,
    /// Carry on with the queue when the app opens, rather than bringing it
    /// back paused. Off unless asked for: the app otherwise uses no network
    /// at launch that the user did not start.
    #[serde(default)]
    pub resume_on_launch: bool,
    /// A link the browser extension or another app sends goes straight into
    /// the queue with the default options. Only the interface reads it: that
    /// is where a link arrives and where Home would otherwise open it.
    #[serde(default)]
    pub quick_download: bool,
    /// Lend a site's session to the first attempt of every download from it,
    /// YouTube's too. Off, YouTube's waits for a sign-in wall; TikTok's,
    /// Reddit's and X's are lent first either way (`Site::lent_first`).
    #[serde(default)]
    pub session_first: bool,
    /// Keep a download's cover as a picture beside it, named after it.
    #[serde(default)]
    pub save_cover: bool,
    /// Find a song's lyrics on LRCLIB, and where to put them.
    #[serde(default)]
    pub lyrics: LyricsMode,
    /// Show the OpenSubtitles / SubDL search option on video downloads.
    #[serde(default)]
    pub subtitle_search_enabled: bool,
    /// Keys for the subtitle sites, each from the user's own account there.
    /// Empty leaves that site out.
    #[serde(default)]
    pub opensubtitles_api_key: String,
    /// An OpenSubtitles account raises its daily downloads. Empty downloads
    /// without one.
    #[serde(default)]
    pub opensubtitles_username: String,
    #[serde(default)]
    pub opensubtitles_password: String,
    #[serde(default)]
    pub subdl_api_key: String,
    /// On a phone, start downloads only on a connection that does not count
    /// its data. Means nothing on a desktop, which is not asked.
    #[serde(default)]
    pub wifi_only: bool,
    /// Take the parts SponsorBlock marks out of a YouTube download. Off unless
    /// asked for: it sends the video's id to SponsorBlock.
    #[serde(default)]
    pub skip_sponsors: bool,
    /// How often each followed list is read again, in hours.
    #[serde(default = "default_subscription_interval")]
    pub subscription_interval_hours: u32,
    /// New items of a followed list start by themselves; off, they wait paused.
    #[serde(default = "default_true")]
    pub subscription_auto_download: bool,
    #[serde(default = "default_true")]
    pub subscription_notify: bool,
    /// Share through Windows' share sheet instead of the app's own dialog.
    #[serde(default)]
    pub use_system_share: bool,

    // Downloads
    pub download_dir: String,
    pub default_mode: DownloadMode,
    pub default_quality: QualityPreference,
    pub default_container: Option<String>,
    pub max_concurrent_downloads: u32,
    pub auto_retry_count: u32,
    pub filename_template: String,
    /// Connections one download may open on a host that allows it. See
    /// `downloader::segmented`. `serde(default)` so a settings file written
    /// before this existed still loads.
    #[serde(default = "default_connections")]
    pub connections_per_download: u32,
    /// Write tags, a cover and chapters into a finished file.
    #[serde(default = "default_true")]
    pub embed_metadata: bool,
    /// The most all downloads together may take, in kilobytes a second. Zero
    /// is no limit.
    #[serde(default)]
    pub speed_limit_kb: u32,
    /// Run the queue only between `schedule_start` and `schedule_end`, both
    /// `HH:MM` on this computer's clock.
    #[serde(default)]
    pub schedule_enabled: bool,
    #[serde(default = "default_schedule_start")]
    pub schedule_start: String,
    #[serde(default = "default_schedule_end")]
    pub schedule_end: String,

    // Appearance
    pub theme: ThemePreference,
    pub language: String,
    pub reduce_motion: bool,
    pub show_animated_background: bool,
    #[serde(default)]
    pub ui_style: UiStyle,
    #[serde(default)]
    pub ui_style_brand_accent: bool,
    #[serde(default)]
    pub accent_color: AccentColor,
    #[serde(default)]
    pub app_icon: AppIcon,
    /// The launcher icon on pure black rather than the dark tile.
    #[serde(default)]
    pub app_icon_black: bool,
    #[serde(default)]
    pub amoled_dark: bool,

    // Performance
    pub low_resource_mode: bool,
    pub hardware_acceleration: bool,
    pub cache_limit_mb: u64,

    // Advanced
    pub ffmpeg_path: Option<String>,
    pub engine_path: Option<String>,
    pub network_timeout_sec: u64,
    pub proxy_url: Option<String>,
    pub custom_user_agent: Option<String>,
    pub debug_logging: bool,

    /// Whether a signed-in browser may lend the app its YouTube and TikTok
    /// sessions, for content the user pays for or is old enough for. One
    /// switch for both; the extension has one for each. Desktop only; see
    /// `bridge`.
    ///
    /// On by default, because nothing happens until the user deliberately
    /// installs the extension and presses Connect -- making them find a toggle
    /// first would only add a step to the flow they are most likely to abandon.
    ///
    /// `serde(default)` is not decoration here. This blob has no migration:
    /// `load_settings` parses it with `unwrap_or_default()`, so a field missing
    /// from an older install makes the whole object fail to parse and silently
    /// resets every preference the user ever changed.
    #[serde(default = "default_browser_link")]
    pub browser_link_enabled: bool,

    pub hotkeys: BTreeMap<HotkeyAction, String>,

    pub onboarding_complete: bool,
    /// Interactive setup version seen by this install; 0 prompts upgrades once.
    #[serde(default)]
    pub onboarding_version: u32,
}

pub const DEFAULT_FILENAME_TEMPLATE: &str = "{creator} - {title} [{quality}]";
/// Keep in sync with `ONBOARDING_VERSION` in `src/types/index.ts`.
pub const CURRENT_ONBOARDING_VERSION: u32 = 2;

impl Default for Settings {
    fn default() -> Self {
        Self {
            start_with_windows: false,
            // Closing keeps the app in the tray, so downloads carry on; a
            // minimised window stays on the taskbar like any other.
            minimize_to_tray: false,
            close_to_tray: true,
            // Android announces every clipboard read with a banner, and its share
            // sheet is the natural way to hand a link over anyway.
            clipboard_monitoring: !cfg!(target_os = "android"),
            notifications_enabled: true,
            notify_on_complete: true,
            notify_on_error: true,
            hyper_island: true,
            auto_update: default_true(),
            // A new install picks the queue up where it was left. An older one
            // keeps what it had through `serde(default)`, which reads false.
            resume_on_launch: true,
            quick_download: false,
            session_first: false,
            save_cover: false,
            lyrics: LyricsMode::default(),
            subtitle_search_enabled: false,
            opensubtitles_api_key: String::new(),
            opensubtitles_username: String::new(),
            opensubtitles_password: String::new(),
            subdl_api_key: String::new(),
            wifi_only: false,
            skip_sponsors: false,
            subscription_interval_hours: default_subscription_interval(),
            subscription_auto_download: true,
            subscription_notify: true,
            use_system_share: false,

            download_dir: paths::default_download_dir().to_string_lossy().into_owned(),
            default_mode: DownloadMode::Video,
            default_quality: QualityPreference::Best,
            default_container: None,
            max_concurrent_downloads: 3,
            auto_retry_count: 2,
            filename_template: DEFAULT_FILENAME_TEMPLATE.to_string(),
            connections_per_download: default_connections(),
            embed_metadata: default_true(),
            speed_limit_kb: 0,
            schedule_enabled: false,
            schedule_start: default_schedule_start(),
            schedule_end: default_schedule_end(),

            // A phone opens in the phone's own theme, so a light phone's first
            // run is not a dark film. The desktop keeps the dark it has had.
            theme: if cfg!(target_os = "android") {
                ThemePreference::System
            } else {
                ThemePreference::Dark
            },
            language: "en".to_string(),
            reduce_motion: false,
            show_animated_background: true,
            ui_style: UiStyle::Standard,
            ui_style_brand_accent: false,
            accent_color: AccentColor::Orange,
            app_icon: AppIcon::Default,
            app_icon_black: false,
            amoled_dark: false,

            low_resource_mode: false,
            // The GPU pass is an NVIDIA encoder; a phone would only ever fail it.
            hardware_acceleration: !cfg!(target_os = "android"),
            cache_limit_mb: 256,

            ffmpeg_path: None,
            engine_path: None,
            network_timeout_sec: 30,
            proxy_url: None,
            custom_user_agent: None,
            debug_logging: false,

            browser_link_enabled: default_browser_link(),

            hotkeys: HotkeyAction::ALL
                .iter()
                .map(|action| (*action, action.default_accelerator().to_string()))
                .collect(),

            onboarding_complete: false,
            onboarding_version: 0,
        }
    }
}

impl Settings {
    pub fn speed_limit_bytes(&self) -> u64 {
        u64::from(self.speed_limit_kb) * 1024
    }

    /// Whether the schedule lets the queue run at `now`, in minutes past
    /// midnight.
    pub fn schedule_open(&self, now: u32) -> bool {
        match (schedule::minute_of(&self.schedule_start), schedule::minute_of(&self.schedule_end)) {
            (Some(start), Some(end)) if self.schedule_enabled => schedule::in_window(now, start, end),
            _ => true,
        }
    }

    /// Clamp anything that could destabilise the app if a stale or hand-edited
    /// config carried an out-of-range value.
    pub fn sanitize(&mut self) {
        self.max_concurrent_downloads = self.max_concurrent_downloads.clamp(1, 10);
        self.subscription_interval_hours = self.subscription_interval_hours.clamp(1, 48);
        self.auto_retry_count = self.auto_retry_count.min(10);
        self.network_timeout_sec = self.network_timeout_sec.clamp(5, 600);
        self.cache_limit_mb = self.cache_limit_mb.clamp(32, 8192);
        self.connections_per_download = self
            .connections_per_download
            .clamp(1, crate::downloader::segmented::MAX_CONNECTIONS);

        if schedule::minute_of(&self.schedule_start).is_none() {
            self.schedule_start = default_schedule_start();
        }
        if schedule::minute_of(&self.schedule_end).is_none() {
            self.schedule_end = default_schedule_end();
        }

        if self.filename_template.trim().is_empty() {
            self.filename_template = DEFAULT_FILENAME_TEMPLATE.to_string();
        }
        if self.download_dir.trim().is_empty() {
            self.download_dir = paths::default_download_dir().to_string_lossy().into_owned();
        }
        if !matches!(self.language.as_str(), "en" | "tr") {
            self.language = "en".to_string();
        }

        // Empty strings from cleared text fields mean "unset", not "use ''".
        normalize_optional(&mut self.proxy_url);
        normalize_optional(&mut self.custom_user_agent);
        normalize_optional(&mut self.ffmpeg_path);
        normalize_optional(&mut self.engine_path);

        for action in HotkeyAction::ALL {
            self.hotkeys
                .entry(action)
                .or_insert_with(|| action.default_accelerator().to_string());
        }
    }
}

/// Armed wherever the browser link can exist at all, which is the desktop
/// build. A phone has no desktop browser to link to, so it stores `false`
/// rather than a preference that could never take effect.
fn default_browser_link() -> bool {
    cfg!(windows)
}

/// Eight is what download managers have long settled on: enough to fill most
/// lines, few enough that hosts rarely object.
fn default_connections() -> u32 {
    8
}

fn default_subscription_interval() -> u32 {
    6
}

fn default_true() -> bool {
    true
}

fn default_schedule_start() -> String {
    "02:00".to_string()
}

fn default_schedule_end() -> String {
    "08:00".to_string()
}

fn normalize_optional(value: &mut Option<String>) {
    if let Some(inner) = value {
        if inner.trim().is_empty() {
            *value = None;
        } else {
            *inner = inner.trim().to_string();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_tints_are_the_accents_of_the_colour_table() {
        let table: serde_json::Value =
            serde_json::from_str(include_str!("../../src/theme/colours.json")).unwrap();
        for accent in [
            AccentColor::Orange,
            AccentColor::Blue,
            AccentColor::Emerald,
            AccentColor::Violet,
            AccentColor::Rose,
            AccentColor::Cyan,
            AccentColor::Gray,
        ] {
            let name = serde_json::to_value(accent).unwrap();
            let name = name.as_str().unwrap();
            assert_eq!(table["accents"][name]["accent"].as_str(), Some(accent.hex()), "{name}");
        }
    }

    /// Every app icon has its colours in the table, and the Kotlin side that
    /// switches the launcher knows it.
    #[test]
    fn every_app_icon_is_in_the_colour_table_and_on_the_launcher() {
        let table: serde_json::Value =
            serde_json::from_str(include_str!("../../src/theme/colours.json")).unwrap();
        let mut names: Vec<&str> = table["icons"].as_object().unwrap().keys().map(String::as_str).collect();
        names.sort_unstable();
        let mut ours: Vec<&str> = [
            AppIcon::Default,
            AppIcon::Blue,
            AppIcon::Emerald,
            AppIcon::Violet,
            AppIcon::Rose,
            AppIcon::Cyan,
            AppIcon::Graphite,
        ]
        .map(AppIcon::as_str)
        .to_vec();
        ours.sort_unstable();
        assert_eq!(ours, names);
        let kotlin = include_str!("../gen/android/app/src/main/java/io/universaldownloader/app/LauncherIcons.kt");
        for name in names {
            assert!(kotlin.contains(&format!("\"{name}\"")), "{name} missing from LauncherIcons.ICONS");
        }
    }

    /// The interface paints the same accent: each dark-theme block in
    /// globals.css carries the table's accent and the ink drawn on it.
    #[test]
    fn the_dark_theme_paints_the_accents_of_the_colour_table() {
        let css = include_str!("../../src/styles/globals.css");
        let table: serde_json::Value =
            serde_json::from_str(include_str!("../../src/theme/colours.json")).unwrap();
        for (name, colours) in table["accents"].as_object().unwrap() {
            let selector = format!(":root.dark[data-accent=\"{name}\"]");
            let start = css.find(&selector).unwrap_or_else(|| panic!("{name}: no dark block"));
            let open = start + css[start..].find('{').unwrap();
            let block = &css[open..open + css[open..].find('}').unwrap()];
            let value = |token: &str| {
                let at = block.find(&format!("{token}:")).unwrap_or_else(|| panic!("{name}: no {token}"));
                block[at + token.len() + 1..].trim_start()[..7].to_ascii_uppercase()
            };
            assert_eq!(value("--accent"), colours["accent"].as_str().unwrap(), "{name}");
            assert_eq!(value("--accent-fg"), colours["ink"].as_str().unwrap(), "{name}");
        }
    }

    /// The glows behind the mark are drawn from `--brand-ember` and
    /// `--brand-amber`, so they have to be the mark's own two colours or the
    /// mark sits in a halo of another accent.
    #[test]
    fn the_glow_colours_are_the_marks_of_the_colour_table() {
        let css = include_str!("../../src/styles/globals.css");
        let table: serde_json::Value =
            serde_json::from_str(include_str!("../../src/theme/colours.json")).unwrap();
        for (name, colours) in table["accents"].as_object().unwrap() {
            let selector = if name == "orange" { ":root {".to_string() } else { format!(":root[data-accent=\"{name}\"]") };
            let start = css.find(&selector).unwrap_or_else(|| panic!("{name}: no block"));
            let open = start + css[start..].find('{').unwrap();
            let block = &css[open..open + css[open..].find('}').unwrap()];
            let value = |token: &str| {
                let at = block.find(&format!("{token}:")).unwrap_or_else(|| panic!("{name}: no {token}"));
                block[at + token.len() + 1..].trim_start()[..7].to_ascii_uppercase()
            };
            assert_eq!(value("--brand-ember"), colours["mark"][0].as_str().unwrap(), "{name}");
            assert_eq!(value("--brand-amber"), colours["mark"][1].as_str().unwrap(), "{name}");
        }
    }

    #[test]
    fn a_schedule_that_is_off_or_broken_stops_nothing() {
        let mut settings = Settings {
            schedule_start: "02:00".into(),
            schedule_end: "08:00".into(),
            ..Settings::default()
        };
        assert!(settings.schedule_open(12 * 60), "off");

        settings.schedule_enabled = true;
        assert!(!settings.schedule_open(12 * 60));
        assert!(settings.schedule_open(3 * 60));

        settings.schedule_start = "soon".into();
        assert!(settings.schedule_open(12 * 60), "not to be read, so not to be obeyed");
        settings.sanitize();
        assert_eq!(settings.schedule_start, "02:00");
        assert!(!settings.schedule_open(12 * 60));
    }

    #[test]
    fn settings_saved_before_hyper_island_default_it_on() {
        let mut written = serde_json::to_value(Settings::default()).unwrap();
        assert!(written.as_object_mut().unwrap().remove("hyperIsland").is_some());
        let read: Settings = serde_json::from_value(written).unwrap();
        assert!(read.hyper_island);
    }

    #[test]
    fn settings_saved_before_the_schedule_still_load() {
        let mut written = serde_json::to_value(Settings::default()).unwrap();
        let object = written.as_object_mut().unwrap();
        for key in ["scheduleEnabled", "scheduleStart", "scheduleEnd", "speedLimitKb", "embedMetadata", "autoUpdate", "resumeOnLaunch", "quickDownload", "sessionFirst", "saveCover", "lyrics", "subtitleSearchEnabled", "wifiOnly", "skipSponsors", "subscriptionIntervalHours", "subscriptionAutoDownload", "subscriptionNotify", "useSystemShare", "uiStyle", "uiStyleBrandAccent", "accentColor", "appIcon", "appIconBlack", "amoledDark", "onboardingVersion"] {
            assert!(object.remove(key).is_some(), "{key}");
        }
        let read: Settings = serde_json::from_value(written).unwrap();
        assert_eq!(read.ui_style, UiStyle::Standard);
        assert!(!read.ui_style_brand_accent);
        assert_eq!(read.accent_color, AccentColor::Orange);
        assert_eq!(read.app_icon, AppIcon::Default);
        assert!(!read.app_icon_black);
        assert!(!read.amoled_dark);
        assert!(read.auto_update, "an install from before the switch keeps updating itself");
        assert!(!read.resume_on_launch);
        assert!(!read.session_first, "an install from before the switch keeps its sessions back");
        assert_eq!(read.subscription_interval_hours, 6);
        assert!(read.subscription_auto_download && read.subscription_notify);
        assert!(!read.use_system_share);
        assert!(!read.schedule_enabled);
        assert_eq!(read.schedule_start, "02:00");
        assert!(read.embed_metadata);
        assert_eq!(read.speed_limit_kb, 0);
        assert_eq!(read.lyrics, LyricsMode::Embed);
        assert!(!read.subtitle_search_enabled);
        assert_eq!(read.onboarding_version, 0);
    }

    #[test]
    fn onboarding_version_matches_frontend() {
        let ts = include_str!("../../src/types/index.ts");
        let expected = format!("export const ONBOARDING_VERSION = {CURRENT_ONBOARDING_VERSION};");
        assert!(ts.contains(&expected), "src/types/index.ts missing `{expected}`");
    }
}
