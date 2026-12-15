//! The IPC surface.
//!
//! Every command is thin: validate, delegate, return a typed value. Errors are
//! `AppError`, which serialises into the structured shape the UI knows how to
//! present, so no Rust error text ever reaches a user.

use std::sync::{Arc, Mutex};

use tauri::{AppHandle, Emitter, State};

use crate::media::converter::ConvertManager;
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::media::editor_media::TimelineManager;
use crate::media::export::ExportManager;
use crate::media::range::RangeFetchManager;
use crate::model::{
    BridgeStatus, CacheStats, ConvertFormatInfo, ConvertJob, ConvertRequest, DiagnosticsSnapshot,
    DownloadMode, DownloadRequest, DownloadTask, ExportRequest, ExportState, FetchState, HistoryEntry,
    HistoryRange, KnownLink, MediaMetadata, MediaProbe, PlatformId, QualityPreference, RangeFetchRequest, SourceContext,
    TimelineRequest, TimelineState, ToolInstallProgress, ToolKind, ToolUpdateCheck, ToolsState,
};
use crate::downloader::queue::QueueManager;
use crate::settings::Settings;
use crate::media::{converter, editor_media, export};
use crate::{
    bridge, cache, downloader, filename, log_warn, logging, net, paths, providers, tools, updater,
    util,
};

pub const EVENT_TOOL_PROGRESS: &str = "tools://progress";
pub const EVENT_TOOLS_CHANGED: &str = "tools://changed";
pub const EVENT_SETTINGS_CHANGED: &str = "settings://changed";
pub const EVENT_BRIDGE_CHANGED: &str = "bridge://changed";
/// The browser left a link in the inbox while the app was running. Carries
/// nothing; the window answers with `take_handoffs`.
pub const EVENT_BRIDGE_HANDOFF: &str = "bridge://handoff";
/// Carries nothing; the interface asks `phone_transfer_status`.
pub const EVENT_TRANSFER_CHANGED: &str = "transfer://changed";

pub struct AppState {
    pub db: Arc<Database>,
    pub settings: Arc<Mutex<Settings>>,
    pub queue: Arc<QueueManager>,
    pub converter: Arc<ConvertManager>,
    pub exporter: Arc<ExportManager>,
    pub timeline: Arc<TimelineManager>,
    pub fetcher: Arc<RangeFetchManager>,
}

impl AppState {
    pub fn settings(&self) -> Settings {
        self.settings
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    /// Stop every manager's work on the way out of the app.
    pub fn shutdown_all(&self) {
        self.queue.shutdown();
        self.converter.shutdown();
        self.exporter.shutdown();
        self.timeline.shutdown();
        self.fetcher.shutdown();
    }
}

/// Disk or registry work for a command. A command that is not `async` runs on
/// the main thread, where it holds up the window.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|err| AppError::Other(format!("a background task failed: {err}")))?
}

// -- settings --------------------------------------------------------------

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Settings {
    state.settings()
}

/// Whether this is the first launch after install: no settings have been
/// saved yet. The interface then fills in what only it can know, the system's
/// language, and saves at once, so every later launch keeps what is stored.
#[tauri::command]
pub fn is_first_launch(state: State<'_, AppState>) -> AppResult<bool> {
    Ok(!state.db.settings_saved()?)
}

#[tauri::command]
pub async fn save_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    mut settings: Settings,
) -> AppResult<Settings> {
    settings.sanitize();

    let previous = state.settings();
    // Stored first, so a failed write leaves the app on what is on disk.
    state.db.save_settings(&settings)?;
    {
        let mut guard = state
            .settings
            .lock()
            .map_err(|_| AppError::Other("settings lock was poisoned".into()))?;
        *guard = settings.clone();
    }

    logging::set_debug_enabled(settings.debug_logging);
    downloader::throttle::shared().set(settings.speed_limit_bytes());
    state.queue.schedule_changed();

    // Anything that changes how requests are made invalidates the pooled client.
    if previous.proxy_url != settings.proxy_url
        || previous.custom_user_agent != settings.custom_user_agent
        || previous.network_timeout_sec != settings.network_timeout_sec
    {
        net::invalidate();
    }

    // A changed tool path means the cached discovery result is stale, and the
    // interface has to hear about the new one: nothing else would tell it.
    if previous.engine_path != settings.engine_path || previous.ffmpeg_path != settings.ffmpeg_path {
        let _ = app.emit(EVENT_TOOLS_CHANGED, tools::refresh(&settings).await);
    }

    // The tray menu is built once, in the language saved at start-up.
    #[cfg(desktop)]
    if previous.language != settings.language {
        crate::tray::relabel(&app, &settings.language);
    }

    #[cfg(target_os = "android")]
    if previous.app_icon != settings.app_icon || previous.app_icon_black != settings.app_icon_black {
        if let Err(err) = crate::android::set_app_icon(app.clone(), settings.app_icon, settings.app_icon_black).await {
            log_warn!("android", "app icon could not be updated: {err}");
        }
    }

    if previous.start_with_windows != settings.start_with_windows {
        apply_autostart(&app, settings.start_with_windows);
    }

    // Turning the browser link off has to reach the disk, not just this
    // process: the bridge host runs while the app is closed and reads the same
    // state to decide whether to accept a push.
    if previous.browser_link_enabled != settings.browser_link_enabled {
        apply_browser_link(&app, settings.browser_link_enabled);
    }

    let _ = app.emit(EVENT_SETTINGS_CHANGED, settings.clone());
    Ok(settings)
}

/// `language` is the one a first launch would take, which only the interface
/// can know (see `is_first_launch`); without it, the stored default. Passed in
/// rather than saved afterwards, so a reset is one save and one change heard.
#[tauri::command]
pub async fn reset_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    language: Option<String>,
) -> AppResult<Settings> {
    let current = state.settings();
    let defaults = Settings {
        // Onboarding is a one-time thing; resetting preferences should not
        // replay it.
        onboarding_complete: current.onboarding_complete,
        onboarding_version: current.onboarding_version,
        language: language.unwrap_or_else(|| Settings::default().language),
        ..Settings::default()
    };
    save_settings(app, state, defaults).await
}

fn apply_autostart(app: &AppHandle, enabled: bool) {
    #[cfg(windows)]
    {
        use tauri_plugin_autostart::ManagerExt;
        let manager = app.autolaunch();
        let _ = if enabled {
            manager.enable()
        } else {
            manager.disable()
        };
    }
    #[cfg(not(windows))]
    {
        let _ = (app, enabled);
    }
}

/// The toggle is about the browser's sessions only. Off forgets every session
/// and has the host refuse new ones, but leaves the host registered: it also
/// carries the videos the extension sends to download, which lend the app
/// nothing and must keep working. On registers again, which is what heals a
/// registration an older build removed when it was turned off.
fn apply_browser_link(app: &AppHandle, enabled: bool) {
    if let Err(err) = bridge::set_enabled(enabled) {
        log_warn!("bridge", "could not record the link state: {err}");
    }

    if enabled {
        if let Err(err) = bridge::register() {
            log_warn!("bridge", "could not update the browser registration: {err}");
        }
    }

    let _ = app.emit(EVENT_BRIDGE_CHANGED, ());
}

// -- browser link ----------------------------------------------------------

/// The Connection section polls this while it is on screen. It reads one small
/// file and stats another, and never decrypts the session, so polling is
/// cheaper than watching a file two processes write.
#[tauri::command]
pub async fn bridge_status(app: AppHandle, state: State<'_, AppState>) -> AppResult<BridgeStatus> {
    let (settings, version) = (state.settings(), app.package_info().version.to_string());
    blocking(move || Ok(bridge::status(&settings, &version))).await
}

/// Repair: point every supported browser back at this installation's helper.
///
/// One button for every broken shape of the link -- a browser update that
/// cleared the value, a second copy of the app that claimed it, an uninstall
/// that took it -- because a user cannot tell those apart and does not have to.
#[tauri::command]
pub fn bridge_repair(app: AppHandle, state: State<'_, AppState>) -> AppResult<BridgeStatus> {
    bridge::register()?;
    let _ = app.emit(EVENT_BRIDGE_CHANGED, ());
    Ok(bridge::status(
        &state.settings(),
        &app.package_info().version.to_string(),
    ))
}

/// Forget the browser and drop the stored session. The registration stays, so
/// reconnecting is one press in the extension rather than a repair.
#[tauri::command]
pub fn bridge_disconnect(app: AppHandle, state: State<'_, AppState>) -> AppResult<BridgeStatus> {
    bridge::disconnect()?;
    let _ = app.emit(EVENT_BRIDGE_CHANGED, ());
    Ok(bridge::status(
        &state.settings(),
        &app.package_info().version.to_string(),
    ))
}

/// Remove one site's stored session, keeping the browser connected.
#[tauri::command]
pub fn bridge_forget_session(
    app: AppHandle,
    state: State<'_, AppState>,
    site: bridge::Site,
) -> AppResult<BridgeStatus> {
    bridge::forget_session(site)?;
    let _ = app.emit(EVENT_BRIDGE_CHANGED, ());
    Ok(bridge::status(&state.settings(), &app.package_info().version.to_string()))
}

/// A support paste. Carries cookie names but never values: a jar without `SID`
/// is a signed-out jar, and that distinction is most of field diagnosis.
#[tauri::command]
pub fn bridge_diagnostics(app: AppHandle, state: State<'_, AppState>) -> String {
    bridge::diagnostics(&state.settings(), &app.package_info().version.to_string())
}

/// Desktop only; the phone receives.
#[tauri::command]
pub async fn phone_transfer_start(
    app: AppHandle,
    sites: Vec<bridge::Site>,
) -> AppResult<bridge::transfer_net::Started> {
    if !bridge::supported() {
        return Err(AppError::Other("sessions are sent from the desktop app".into()));
    }
    let on_change = Arc::new(move |_: bridge::transfer_net::Phase| {
        let _ = app.emit(EVENT_TRANSFER_CHANGED, ());
    });
    bridge::transfer_net::start(sites, on_change).await
}

#[tauri::command]
pub fn phone_transfer_cancel() {
    bridge::transfer_net::cancel();
}

#[tauri::command]
pub fn phone_transfer_status() -> Option<bridge::transfer_net::Phase> {
    bridge::transfer_net::phase()
}

/// Phone only.
#[tauri::command]
pub async fn phone_transfer_receive(
    app: AppHandle,
    code: String,
) -> AppResult<bridge::transfer_net::Received> {
    if !cfg!(target_os = "android") {
        return Err(AppError::Other("sessions are received by the phone app".into()));
    }
    let received = bridge::transfer_net::receive(&code).await;
    let _ = app.emit(EVENT_BRIDGE_CHANGED, ());
    Ok(received)
}

/// The links the browser left for the app, oldest first, each handed out once.
///
/// Asked when the window opens -- a launch by the bridge host leaves its link
/// before the window can listen for anything -- and again on
/// `EVENT_BRIDGE_HANDOFF` while it runs. Empty where there is no desktop
/// browser to send anything.
#[tauri::command]
pub fn take_handoffs() -> AppResult<Vec<bridge::handoff::Handoff>> {
    if !bridge::supported() {
        return Ok(Vec::new());
    }
    bridge::handoff::take_all()
}

// -- tools -----------------------------------------------------------------

#[tauri::command]
pub async fn get_tools(state: State<'_, AppState>) -> AppResult<ToolsState> {
    Ok(tools::discovered(&state.settings()).await)
}

#[tauri::command]
pub async fn refresh_tools(app: AppHandle, state: State<'_, AppState>) -> AppResult<ToolsState> {
    let tools = tools::refresh(&state.settings()).await;
    let _ = app.emit(EVENT_TOOLS_CHANGED, tools.clone());
    Ok(tools)
}

#[tauri::command]
pub async fn install_tool(
    app: AppHandle,
    state: State<'_, AppState>,
    tool: ToolKind,
) -> AppResult<ToolsState> {
    let settings = state.settings();
    let emitter = app.clone();

    let on_progress = move |received: u64, total: Option<u64>, stage: &str| {
        let _ = emitter.emit(
            EVENT_TOOL_PROGRESS,
            ToolInstallProgress {
                tool,
                received_bytes: received,
                total_bytes: total,
                stage: stage.to_string(),
            },
        );
    };

    let result = tools::install(tool, &settings, &on_progress).await;

    // Published on failure too. Every screen that shows a tool reads it from
    // this event, and a failed update can still have changed what is on disk.
    let tools = tools::snapshot();
    let _ = app.emit(EVENT_TOOLS_CHANGED, tools.clone());

    result?;
    Ok(tools)
}

/// Whether a newer release of a tool than the one in use has been published.
/// Nothing is downloaded: the interface installs only when the answer is yes,
/// which is what keeps "check for update" from fetching a current tool again.
#[tauri::command]
pub async fn check_tool_update(
    app: AppHandle,
    state: State<'_, AppState>,
    tool: ToolKind,
) -> AppResult<ToolUpdateCheck> {
    match tools::check_update(tool, &state.settings()).await {
        Ok(check) => Ok(check),
        Err(err) => {
            log_warn!("tools", "the {} update check failed: {err}", tool.as_str());
            Err(net::explain_failure(&app, err).await)
        }
    }
}

// -- analysis --------------------------------------------------------------

/// Cheap, synchronous, and called on every keystroke in the URL field, so the
/// platform indicator updates without a round trip to any network.
#[tauri::command]
pub fn detect_platform(url: String) -> PlatformId {
    providers::detect::detect_platform(&url)
}

/// `source` is the page a link from the browser extension was playing on, with
/// the headers it was fetched under: a stream from an embedded player is often
/// refused without its Referer, and Home analyses such a link before anything
/// is downloaded, so the analysis needs them as much as the download does.
#[tauri::command]
pub async fn analyze_url(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
    source: Option<SourceContext>,
) -> AppResult<MediaMetadata> {
    let settings = state.settings();
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidUrl("no address was given".into()));
    }
    let metadata = match providers::analyze_with_source(trimmed, &settings, source.as_ref()).await {
        Ok(metadata) => metadata,
        Err(err) => return Err(net::explain_failure(&app, err).await),
    };
    providers::remember_analysis(trimmed, &settings, &metadata);
    Ok(metadata)
}

/// The song a download names: `entry` of the album or playlist at `url`, or
/// the song at `url` itself.
async fn song_item(url: &str, entry: Option<u32>, settings: &crate::settings::Settings) -> AppResult<MediaMetadata> {
    let metadata = match providers::recent_analysis(url, settings) {
        Some(metadata) => metadata,
        None => {
            let metadata = providers::analyze(url, settings).await?;
            providers::remember_analysis(url, settings, &metadata);
            metadata
        }
    };
    providers::select_entry(metadata, entry)
}

/// A song from Spotify, with the recordings it may be, to pick from when the
/// one found is wrong.
#[tauri::command]
pub async fn song_choices(
    state: State<'_, AppState>,
    url: String,
    entry: Option<u32>,
) -> AppResult<crate::model::MusicTags> {
    let settings = state.settings();
    let item = song_item(&url, entry, &settings).await?;
    providers::spotify::choices(item, &settings).await
}

/// Keep `choice` as the recording of a song from Spotify, and get it again:
/// the download `task_id` once more, or, with no task, the song's analysis.
/// A finished download's file is the wrong song, and goes.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn choose_song(
    state: State<'_, AppState>,
    url: String,
    entry: Option<u32>,
    choice: String,
    candidate: Option<crate::model::SongCandidate>,
    turned_down: Option<String>,
    task_id: Option<String>,
) -> AppResult<Option<MediaMetadata>> {
    let settings = state.settings();
    let item = song_item(&url, entry, &settings).await?;
    let page_url = item
        .music
        .as_ref()
        .map(|song| song.page_url.clone())
        .ok_or_else(|| AppError::Unsupported("this is not a song from Spotify".into()))?;
    providers::spotify::choose(&page_url, choice.trim(), candidate, turned_down.as_deref(), &settings).await?;
    // A song's own analysis holds the recording it was matched to.
    providers::forget_analysis(&url);

    if let Some(id) = task_id {
        if let Some(task) = state.queue.list().into_iter().find(|task| task.id == id) {
            if task.status == crate::model::DownloadStatus::Completed {
                if let Some(path) = task.output_path.as_deref() {
                    if let Err(err) = std::fs::remove_file(path) {
                        log_warn!("commands", "the wrong song's file was not removed: {err}");
                    }
                }
            }
            state.queue.retry(&id);
        }
        return Ok(None);
    }

    let metadata = providers::analyze(&url, &settings).await?;
    providers::remember_analysis(&url, &settings, &metadata);
    Ok(Some(metadata))
}

/// Subtitles for a film or an episode, from every subtitle site with a key set.
#[tauri::command]
pub async fn search_subtitles(
    state: State<'_, AppState>,
    query: crate::model::SubtitleQuery,
) -> AppResult<crate::model::SubtitleSearch> {
    providers::subsearch::search(&query, &state.settings()).await
}

#[tauri::command]
pub async fn get_thumbnail(state: State<'_, AppState>, url: String) -> AppResult<String> {
    cache::thumbnail_data_url(&url, &state.settings()).await
}

/// What the current option set would actually download.
///
/// The UI sends the metadata it already holds back for this: running the real
/// `plan::build` is the only way for the displayed quality, container and size
/// to be guaranteed to match what the download will do. A second copy of the
/// selection rules in TypeScript would drift the first time either changed.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanSummary {
    pub label: String,
    pub quality_label: String,
    pub container: String,
    pub needs_merge: bool,
    pub needs_ffmpeg: bool,
    pub estimated_bytes: Option<u64>,
    pub video_format_id: Option<String>,
    pub audio_format_id: Option<String>,
    pub stage_count: u32,
}

/// All that can be said of a list before any of it has been read. The best of
/// a video usually comes as two streams, and a container asked for is a
/// conversion, so FFmpeg is only spared by Auto with the source's own container.
fn list_summary(request: &DownloadRequest) -> PlanSummary {
    let merges = request.mode == DownloadMode::Video && request.quality != QualityPreference::Auto;
    PlanSummary {
        label: String::new(),
        quality_label: String::new(),
        container: request.container.clone().unwrap_or_default(),
        needs_merge: merges,
        needs_ffmpeg: merges || request.container.is_some(),
        estimated_bytes: None,
        video_format_id: None,
        audio_format_id: None,
        stage_count: 1,
    }
}

#[tauri::command]
pub fn summarize_plan(
    metadata: crate::model::MediaMetadata,
    request: DownloadRequest,
) -> AppResult<PlanSummary> {
    if metadata.listing {
        return Ok(list_summary(&request));
    }
    let plan = crate::downloader::plan::for_request(&metadata, &request)?;

    // The engine merges for itself, so only a native two-stream download or a
    // conversion actually requires FFmpeg to be present.
    let needs_ffmpeg =
        (plan.needs_merge && !plan.needs_engine) || plan.convert_to.is_some();

    Ok(PlanSummary {
        label: plan.label.clone(),
        quality_label: plan.quality_label.clone(),
        container: plan.container.clone(),
        needs_merge: plan.needs_merge,
        needs_ffmpeg,
        estimated_bytes: plan.estimated_bytes,
        video_format_id: plan.video.as_ref().map(|f| f.id.clone()),
        audio_format_id: plan.audio.as_ref().map(|f| f.id.clone()),
        stage_count: plan.stage_count(),
    })
}

// -- queue -----------------------------------------------------------------

#[tauri::command]
pub fn list_downloads(state: State<'_, AppState>) -> Vec<DownloadTask> {
    state.queue.list()
}

#[tauri::command]
pub fn enqueue_download(state: State<'_, AppState>, request: DownloadRequest) -> DownloadTask {
    state.queue.enqueue(request)
}

/// Which of `urls` the app already has: finished, with the file still there,
/// or in the queue right now. Asked as a link is shown, so the screen can say
/// so before anyone presses Download a second time.
#[tauri::command]
pub async fn find_downloaded(state: State<'_, AppState>, urls: Vec<String>) -> AppResult<Vec<KnownLink>> {
    let db = Arc::clone(&state.db);
    let (urls, found) = blocking(move || {
        let found = db.history_files(&urls)?;
        Ok((urls, found))
    })
    .await?;
    let mut known: Vec<KnownLink> = found
        .into_iter()
        .map(|(url, file_path, downloaded_at)| KnownLink {
            url,
            queued: false,
            file_path: Some(file_path),
            downloaded_at: Some(downloaded_at),
        })
        .collect();

    for task in state.queue.list() {
        if task.status == crate::model::DownloadStatus::Queued || task.status.is_active() {
            if let Some(url) = urls.iter().find(|url| **url == task.url || **url == task.request.url) {
                match known.iter_mut().find(|link| link.url == *url) {
                    Some(link) => link.queued = true,
                    None => known.push(KnownLink {
                        url: url.clone(),
                        queued: true,
                        file_path: None,
                        downloaded_at: None,
                    }),
                }
            }
        }
    }
    Ok(known)
}

/// Queue every item of a carousel, gallery or album as its own task.
///
/// Items are addressed by position within the link: a carousel's items have
/// no addresses of their own. The analysis the user is looking at already
/// lists them, so it is what the tasks are made from, and what they download.
///
/// `entries` picks some of the items by position, in the order the source
/// lists them; `None` queues them all. A position the post no longer has is
/// refused, and nothing is queued.
#[tauri::command]
pub async fn enqueue_gallery(
    state: State<'_, AppState>,
    request: DownloadRequest,
    entries: Option<Vec<u32>>,
) -> AppResult<Vec<DownloadTask>> {
    let settings = state.settings();
    let metadata = match providers::recent_analysis(&request.url, &settings) {
        Some(metadata) => metadata,
        None => {
            let metadata = providers::analyze_with_source(&request.url, &settings, request.source.as_ref()).await?;
            providers::remember_analysis(&request.url, &settings, &metadata);
            metadata
        }
    };

    let requests = providers::gallery_requests(&metadata, &request, entries.as_deref())?;
    // One creation time for the whole album: the Downloads screen lists newest
    // first, so entries stamped one by one would read backwards there.
    let created_at = util::now_ms();
    Ok(state.queue.enqueue_batch(requests, created_at, crate::model::DownloadStatus::Queued))
}

#[tauri::command]
pub fn pause_download(state: State<'_, AppState>, id: String) {
    state.queue.pause(&id);
}

/// Try the line again now, rather than when the wait runs out.
#[tauri::command]
pub fn retry_waiting_downloads(state: State<'_, AppState>) {
    state.queue.try_line_now();
}

#[tauri::command]
pub fn resume_download(state: State<'_, AppState>, id: String) {
    state.queue.resume(&id);
}

#[tauri::command]
pub fn cancel_download(state: State<'_, AppState>, id: String) {
    state.queue.cancel(&id);
}

#[tauri::command]
pub fn retry_download(state: State<'_, AppState>, id: String) {
    state.queue.retry(&id);
}

#[tauri::command]
pub fn remove_download(state: State<'_, AppState>, id: String) {
    state.queue.remove(&id);
}

/// How many hosts are being held to fewer connections than the setting.
#[tauri::command]
pub fn host_limit_count() -> u32 {
    downloader::host_limits::count()
}

#[tauri::command]
pub fn forget_host_limits() {
    downloader::host_limits::forget_all();
}

#[tauri::command]
pub fn queue_outlook(state: State<'_, AppState>) -> crate::downloader::queue::QueueOutlook {
    state.queue.outlook()
}

/// Start what the schedule is keeping back, until the queue runs out.
#[tauri::command]
pub fn run_outside_schedule(state: State<'_, AppState>) {
    state.queue.run_outside_schedule();
}

#[tauri::command]
pub fn set_after_queue(state: State<'_, AppState>, after: crate::downloader::schedule::AfterQueue) {
    state.queue.set_after(after);
}

#[tauri::command]
pub fn pause_all_downloads(state: State<'_, AppState>) {
    state.queue.pause_all();
}

#[tauri::command]
pub fn resume_all_downloads(state: State<'_, AppState>) {
    state.queue.resume_all();
}

#[tauri::command]
pub fn clear_finished_downloads(state: State<'_, AppState>) {
    state.queue.clear_finished();
}

#[tauri::command]
pub fn reorder_download(state: State<'_, AppState>, id: String, delta: i32) {
    state.queue.reorder(&id, delta);
}

#[tauri::command]
pub fn set_download_order(state: State<'_, AppState>, ids: Vec<String>) {
    state.queue.set_order(&ids);
}

// -- conversion ------------------------------------------------------------

/// The formats the converter can write. Served rather than hard-coded in the
/// UI so the list on screen is the list the backend will actually accept.
#[tauri::command]
pub fn convert_formats() -> Vec<ConvertFormatInfo> {
    converter::catalogue()
}

/// Read a local file so the UI can show what it is before offering to convert
/// it. Also the point at which an unreadable or non-media file is rejected.
#[tauri::command]
pub async fn probe_media(path: String) -> AppResult<MediaProbe> {
    converter::probe(path.trim()).await
}

#[tauri::command]
pub fn list_conversions(state: State<'_, AppState>) -> Vec<ConvertJob> {
    state.converter.list()
}

#[tauri::command]
pub async fn enqueue_conversions(
    state: State<'_, AppState>,
    request: ConvertRequest,
) -> AppResult<Vec<ConvertJob>> {
    state.converter.enqueue(request).await
}

#[tauri::command]
pub fn cancel_conversion(state: State<'_, AppState>, id: String) {
    state.converter.cancel(&id);
}

#[tauri::command]
pub fn retry_conversion(state: State<'_, AppState>, id: String) {
    state.converter.retry(&id);
}

#[tauri::command]
pub fn remove_conversion(state: State<'_, AppState>, id: String) {
    state.converter.remove(&id);
}

// -- the editor ------------------------------------------------------------

#[tauri::command]
pub fn export_state(state: State<'_, AppState>) -> ExportState {
    state.exporter.state()
}

/// Keep the marked ranges of the open file and join them into one result.
/// Replaces an export already running.
#[tauri::command]
pub async fn start_export(state: State<'_, AppState>, request: ExportRequest) -> AppResult<()> {
    state.exporter.start(request).await
}

#[tauri::command]
pub fn cancel_export(state: State<'_, AppState>) {
    state.exporter.cancel();
}

/// Where an export of `path` lands when no folder is chosen, if that is not
/// beside it; `None` when it is. The inspector's location row asks, because
/// only this side knows which folders are the app's own -- a clip brought in
/// from a link sits in one, and its export goes to the download folder instead.
#[tauri::command]
pub fn export_default_dir(state: State<'_, AppState>, path: String) -> Option<String> {
    state.exporter.default_dir(std::path::Path::new(path.trim()))
}

/// Where a copied cut is allowed to begin, in seconds from the start.
///
/// The editor asks once per file it opens and draws the marks on the timeline,
/// so that a cut which is about to land earlier than the handle says it will is
/// something the user can see rather than something they discover afterwards.
#[tauri::command]
pub async fn media_keyframes(path: String) -> AppResult<Vec<f64>> {
    export::keyframes(path.trim()).await
}

#[tauri::command]
pub fn fetch_state(state: State<'_, AppState>) -> FetchState {
    state.fetcher.state()
}

/// Bring a link, or the marked piece of one, into the editor as a local file.
/// Replaces a fetch already running.
///
/// A source that cannot hand over a piece of itself is fetched whole rather
/// than refused, and the published state says which of the two happened: the
/// user wanted a file to edit, and the long way round still produces one.
#[tauri::command]
pub async fn start_range_fetch(
    state: State<'_, AppState>,
    request: RangeFetchRequest,
) -> AppResult<()> {
    state.fetcher.start(request).await
}

#[tauri::command]
pub fn cancel_range_fetch(state: State<'_, AppState>) {
    state.fetcher.cancel();
}

#[tauri::command]
pub fn timeline_state(state: State<'_, AppState>) -> TimelineState {
    state.timeline.state()
}

/// Draw one of the two things the timeline is made of.
///
/// Asked for twice per view, once for each kind, and answered in the order the
/// two arrive. A request naming a new token supersedes whatever is still being
/// drawn, which is what a zoom is: the window on screen has changed, and the
/// picture being drawn is of the window it replaced.
#[tauri::command]
pub fn request_timeline(state: State<'_, AppState>, request: TimelineRequest) {
    state.timeline.request(request);
}

#[tauri::command]
pub fn cancel_timeline(state: State<'_, AppState>) {
    state.timeline.cancel();
}

/// One frame of a file, as a data URI.
///
/// For the files the window will not decode: the strip, the peaks and the marks
/// all still work, so a file the webview cannot play loses its moving picture
/// rather than its place in the editor.
#[tauri::command]
pub async fn frame_at(path: String, seconds: f64, height: u32) -> AppResult<String> {
    editor_media::frame_at(path.trim(), seconds, height).await
}

/// Let the webview read one file, so a `<video>` element can play it.
///
/// The asset protocol is enabled with an empty scope: nothing on disk is
/// readable until something here says so, and what says so is the user having
/// picked that file in a dialog or dropped it on the window. Granting the
/// whole file system once at build time would have been one line of config and
/// a standing offer to every page the webview ever loads.
///
/// A phone needs it as much as the desktop: the editor there plays the copy
/// that the system picker's choice was written to. It is streamed by the
/// Kotlin side, which is told about the file as well (see `android::allow_media`).
#[tauri::command]
pub fn allow_media_preview(app: AppHandle, path: String) -> AppResult<()> {
    use tauri::Manager;

    let file = std::path::PathBuf::from(path.trim());
    if !file.is_file() {
        return Err(AppError::Io(format!("{} is not a file", file.display())));
    }
    app.asset_protocol_scope()
        .allow_file(&file)
        .map_err(|err| AppError::Other(format!("that file could not be opened for preview: {err}")))?;
    #[cfg(target_os = "android")]
    crate::android::allow_media(&app, &file)?;
    Ok(())
}

/// Prepare a cached MP4 preview proxy for an animated GIF and allow the webview
/// to read it, so the editor's `<video>` element can play and scrub it smoothly.
#[tauri::command]
pub async fn prepare_gif_preview(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> AppResult<String> {
    let preview = editor_media::preview_proxy(path.trim(), state.settings().cache_limit_mb).await?;
    allow_media_preview(app, preview.clone())?;
    Ok(preview)
}

#[tauri::command]
pub fn clear_finished_conversions(state: State<'_, AppState>) {
    state.converter.clear_finished();
}

// -- history ---------------------------------------------------------------

#[tauri::command]
pub async fn list_history(
    state: State<'_, AppState>,
    query: Option<String>,
    limit: Option<u32>,
    offset: Option<u32>,
    filter: Option<crate::db::HistoryFilter>,
) -> AppResult<Vec<HistoryEntry>> {
    let query = query.filter(|value| !value.trim().is_empty());
    let db = Arc::clone(&state.db);
    blocking(move || {
        db.history_page(
            query.as_deref(),
            &filter.unwrap_or_default(),
            limit.unwrap_or(100).min(500),
            offset.unwrap_or(0),
        )
    })
    .await
}

/// The sites the history holds something from.
#[tauri::command]
pub fn history_platforms(state: State<'_, AppState>) -> AppResult<Vec<crate::model::PlatformId>> {
    state.db.history_platforms()
}

/// How many entries `range` would take; the whole history when it is left
/// out, which is what the History screen's own count asks for.
#[tauri::command]
pub fn count_history(state: State<'_, AppState>, range: Option<HistoryRange>) -> AppResult<u32> {
    let since = range.unwrap_or(HistoryRange::All).cutoff(util::now_ms());
    state.db.history_count(since)
}

#[tauri::command]
pub fn delete_history_entry(state: State<'_, AppState>, id: i64) -> AppResult<()> {
    state.db.history_delete(id)
}

/// Take `range` out of the history and say how many entries went. The cutoff
/// is worked out here, on the clock that stamped the entries, rather than sent
/// by the interface.
///
/// The file is compacted afterwards, and only when something left it. That is
/// housekeeping, not the clear: by then the entries are gone, and a compaction
/// that fails -- the browser link's helper holding the file past the busy
/// timeout, no room for the copy VACUUM writes -- must not turn into "could not
/// clear" for a clear that worked.
#[tauri::command]
pub async fn clear_history(state: State<'_, AppState>, range: Option<HistoryRange>) -> AppResult<u32> {
    let since = range.unwrap_or(HistoryRange::All).cutoff(util::now_ms());
    let db = Arc::clone(&state.db);
    blocking(move || {
        let removed = db.history_clear(since)?;
        if removed > 0 {
            if let Err(err) = db.vacuum() {
                log_warn!("history", "could not compact the database after clearing: {err}");
            }
        }
        Ok(removed)
    })
    .await
}

// -- filesystem ------------------------------------------------------------

#[tauri::command]
pub fn path_exists(path: String) -> bool {
    std::path::Path::new(&path).exists()
}

/// Live preview for the file-name template field in Settings.
#[tauri::command]
pub fn preview_filename(template: String) -> String {
    let date = chrono::Local::now().format("%Y-%m-%d").to_string();
    let context = filename::NameContext {
        title: "How It Works",
        creator: Some("Creator"),
        quality: "1080p",
        platform: "youtube",
        date: &date,
        ext: "mp4",
    };
    let mut parts = filename::render_folders(&template, &context);
    parts.push(format!("{}.mp4", filename::render_template(&template, &context)));
    parts.join(std::path::MAIN_SEPARATOR_STR)
}

// -- finished files --------------------------------------------------------
//
// Opening, showing and sharing a file the app wrote, on every platform; see
// `files` for why the webview may not open paths itself. All are async:
// a sync command runs on the main thread, and sharing on Windows waits for it.

#[tauri::command]
pub async fn open_file(app: AppHandle, path: String) -> AppResult<()> {
    crate::files::open(app, path).await
}

#[tauri::command]
pub async fn reveal_file(app: AppHandle, path: String) -> AppResult<()> {
    crate::files::reveal(app, path).await
}

#[tauri::command]
pub async fn share_file(app: AppHandle, path: String) -> AppResult<()> {
    crate::files::share(app, path).await
}

#[tauri::command]
pub async fn check_shareable(path: String) -> AppResult<()> {
    crate::files::check_shareable(path).await
}

#[tauri::command]
pub async fn copy_file(path: String) -> AppResult<()> {
    crate::files::copy(path).await
}

#[tauri::command]
pub async fn share_to(path: String, target: crate::files::ShareTarget) -> AppResult<()> {
    crate::files::share_to(path, target).await
}

#[tauri::command]
pub async fn open_log_dir() -> AppResult<()> {
    crate::files::open_log_dir().await
}

/// Where the unpacked extension is kept and which version it holds, brought
/// up to date first so the path shown is one that exists.
#[tauri::command]
pub async fn extension_folder() -> AppResult<crate::model::ExtensionFolder> {
    tauri::async_runtime::spawn_blocking(|| -> AppResult<crate::model::ExtensionFolder> {
        crate::extension_copy::sync()?;
        Ok(crate::model::ExtensionFolder {
            path: crate::extension_copy::dir()?.to_string_lossy().into_owned(),
            version: crate::extension_copy::version_on_disk(),
            firefox_path: crate::extension_copy::firefox_on_disk()
                .map(|path| path.to_string_lossy().into_owned()),
        })
    })
    .await
    .map_err(|err| AppError::Other(format!("the extension folder could not be read: {err}")))?
}

#[tauri::command]
pub async fn open_extension_dir() -> AppResult<()> {
    crate::files::open_extension_dir().await
}

#[tauri::command]
pub async fn reveal_firefox_addon() -> AppResult<()> {
    crate::files::reveal_firefox_addon().await
}

#[tauri::command]
pub async fn open_download_dir(state: State<'_, AppState>) -> AppResult<()> {
    let dir = state.settings().download_dir;
    crate::files::open_download_dir(dir).await
}

// -- mobile platform -------------------------------------------------------
//
// What the dialog and drag-and-drop APIs do on the desktop has to be asked of
// the OS on Android. The interface only calls these there; elsewhere they
// refuse rather than pretend.

#[cfg(not(target_os = "android"))]
fn android_only<T>() -> AppResult<T> {
    Err(AppError::Other("this is only available on Android".into()))
}

#[tauri::command]
pub async fn platform_open_app_settings(app: AppHandle) -> AppResult<()> {
    #[cfg(target_os = "android")]
    return crate::android::open_app_settings(app).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        android_only()
    }
}

/// `images` widens the picker to photos as well, which the converter takes and
/// the editor does not.
#[tauri::command]
pub async fn platform_pick_media_files(
    app: AppHandle,
    images: Option<bool>,
) -> AppResult<Vec<String>> {
    #[cfg(target_os = "android")]
    return crate::android::pick_media_files(app, images.unwrap_or(false)).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, images);
        android_only()
    }
}

#[tauri::command]
pub async fn platform_set_system_bars(
    app: AppHandle,
    dark: bool,
    color: Option<String>,
) -> AppResult<()> {
    #[cfg(target_os = "android")]
    return crate::android::set_system_bars(app, dark, color).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, dark, color);
        Ok(())
    }
}

#[tauri::command]
pub async fn platform_device_ui_hint(app: AppHandle) -> AppResult<Option<serde_json::Value>> {
    #[cfg(target_os = "android")]
    return crate::android::device_ui_hint(app)
        .await
        .map(|hint| serde_json::to_value(hint).ok());
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(None)
    }
}

#[tauri::command]
pub async fn platform_haptic(app: AppHandle, kind: String) -> AppResult<()> {
    #[cfg(target_os = "android")]
    return crate::android::haptic(app, kind).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, kind);
        Ok(())
    }
}

/// Hold the screen upright while the first-run film plays. A desktop window
/// has no way up to hold, so there it succeeds without doing anything.
#[tauri::command]
pub async fn platform_set_portrait_lock(app: AppHandle, locked: bool) -> AppResult<()> {
    #[cfg(target_os = "android")]
    return crate::android::set_portrait_lock(app, locked).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, locked);
        Ok(())
    }
}

/// On the phone, which package this copy runs as and which of the app's
/// other packages is installed beside it; nothing on the desktop.
#[tauri::command]
pub async fn platform_package_status(app: AppHandle) -> AppResult<Option<serde_json::Value>> {
    #[cfg(target_os = "android")]
    return crate::android::package_status(app)
        .await
        .map(|status| serde_json::to_value(status).ok());
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(None)
    }
}

#[tauri::command]
pub async fn platform_open_package(app: AppHandle, name: String) -> AppResult<()> {
    #[cfg(target_os = "android")]
    return crate::android::open_package(app, name).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, name);
        Err(AppError::Other("only the phone app has packages".into()))
    }
}

#[tauri::command]
pub async fn platform_uninstall_package(app: AppHandle, name: String) -> AppResult<()> {
    #[cfg(target_os = "android")]
    return crate::android::uninstall_package(app, name).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, name);
        Err(AppError::Other("only the phone app has packages".into()))
    }
}

#[tauri::command]
pub async fn platform_take_shared_text(app: AppHandle) -> AppResult<Option<String>> {
    #[cfg(target_os = "android")]
    return crate::android::take_shared_text(app).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(None)
    }
}

// -- app updates -----------------------------------------------------------

/// Whether a newer build has been released. `None` when this one is current,
/// and always for a copy that no installer made.
#[tauri::command]
pub async fn check_app_update(state: State<'_, AppState>) -> AppResult<Option<updater::AppUpdate>> {
    let settings = state.settings();
    // Offline or on a stalled network this runs while the app is in use, so it
    // is bounded rather than left to the transport timeouts.
    let outcome = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        updater::check(&settings),
    )
    .await
    .unwrap_or_else(|_| Err(AppError::Network("the update check timed out".into())));

    // The automatic check says nothing on screen when it fails -- being
    // offline is not worth interrupting anyone over -- so the log is the only
    // place a check that never succeeds can be seen at all.
    if let Err(err) = &outcome {
        log_warn!("updater", "the update check failed: {err}");
    }
    outcome
}

/// The commit this build was made from. Releases carry no version number, so
/// this is what the About page names a build by; empty when it is unknown.
#[tauri::command]
pub fn get_build_commit() -> &'static str {
    updater::build_commit()
}

/// Download a newer build. The phone then opens the system installer on it;
/// the desktop only stages the file, verified, for `apply_app_update` to run
/// once nothing would be interrupted by it.
#[tauri::command]
pub async fn install_app_update(
    app: AppHandle,
    state: State<'_, AppState>,
    update: updater::AppUpdate,
) -> AppResult<()> {
    #[cfg(any(target_os = "android", windows))]
    {
        let settings = state.settings();
        let emitter = app.clone();
        let on_progress = move |received: u64, total: Option<u64>, _stage: &str| {
            let _ = emitter.emit(
                updater::EVENT_UPDATE_PROGRESS,
                updater::UpdateProgress {
                    received_bytes: received,
                    total_bytes: total,
                },
            );
        };

        #[cfg(target_os = "android")]
        {
            let apk =
                updater::download(&update, &crate::android::update_dir(), &settings, &on_progress)
                    .await?;
            crate::android::install_apk(app, apk.to_string_lossy().into_owned()).await
        }
        #[cfg(windows)]
        {
            updater::download(&update, &paths::updates_dir()?, &settings, &on_progress).await?;
            Ok(())
        }
    }
    #[cfg(not(any(target_os = "android", windows)))]
    {
        let _ = (app, state, update);
        no_self_update()
    }
}

/// Replace the running app with the build `install_app_update` staged: start
/// its installer, then leave so the files are free to be replaced. Does not
/// return when it works -- the installer starts the new build when it is done.
#[tauri::command]
pub async fn apply_app_update(
    app: AppHandle,
    state: State<'_, AppState>,
    update: updater::AppUpdate,
) -> AppResult<()> {
    #[cfg(windows)]
    {
        use tauri::Manager;

        let staging = update.clone();
        let installer = blocking(move || updater::staged(&staging, &paths::updates_dir()?)).await?;

        // A window the user has put away in the tray comes back put away.
        let minimized = app
            .get_webview_window("main")
            .is_some_and(|window| !window.is_visible().unwrap_or(true));
        updater::launch_installer(&installer, minimized)?;
        crate::log_info!("updater", "handing over to {}", installer.display());

        // The same way out as Quit in the tray menu. Closing the window would
        // not do: with close-to-tray on that only hides it, and the process
        // the installer needs gone would still be holding its files.
        state.shutdown_all();
        app.exit(0);
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (app, state, update);
        no_self_update()
    }
}

#[cfg(not(windows))]
fn no_self_update<T>() -> AppResult<T> {
    Err(AppError::Other("this build does not install its own updates".into()))
}

// -- cache and diagnostics -------------------------------------------------

#[tauri::command]
pub async fn cache_stats() -> AppResult<CacheStats> {
    blocking(cache::stats).await
}

#[tauri::command]
pub async fn clear_cache() -> AppResult<()> {
    blocking(cache::clear).await
}

#[tauri::command]
pub fn get_diagnostics(app: AppHandle, state: State<'_, AppState>) -> AppResult<DiagnosticsSnapshot> {
    let settings = state.settings();
    let snapshot = tools::snapshot();

    Ok(DiagnosticsSnapshot {
        app_version: app.package_info().version.to_string(),
        os: os_label(),
        engine: snapshot.engine,
        ffmpeg: snapshot.ffmpeg,
        // A support paste that does not say whether a JavaScript runtime was
        // present cannot explain the one failure this tool exists for.
        #[cfg(not(target_os = "android"))]
        js_runtime: snapshot.js_runtime,
        download_dir: settings.download_dir,
        db_path: paths::database_path()?.to_string_lossy().into_owned(),
        log_path: paths::logs_dir()?.to_string_lossy().into_owned(),
        active_downloads: state.queue.active_count(),
        queued_downloads: state.queue.queued_count(),
    })
}

/// How the operating system calls itself, the way a person would write it.
///
/// `std::env::consts::OS` beside the raw version reads "windows 10.0.26200",
/// which is wrong twice over: Windows 11 still reports major version 10, so
/// that string names the wrong Windows, and nobody says their system in
/// lowercase with a three-part number. `os_info` has already done both pieces
/// of work -- it reads the edition out of the registry and checks the build
/// against the 22000 that separates 11 from 10 -- so the name comes from
/// there. The build number is kept, because it is the part of that string a
/// support paste is actually for.
fn os_label() -> String {
    let info = os_info::get();
    let name = info
        .edition()
        .map(str::to_owned)
        .unwrap_or_else(|| info.os_type().to_string());

    match info.version() {
        os_info::Version::Unknown => name,
        // The edition already names the release on Windows; all the version
        // adds that the name does not is the build.
        os_info::Version::Semantic(_, _, build) if cfg!(windows) => {
            format!("{name} (build {build})")
        }
        // Everywhere else the version is the release. Android reports "16",
        // which arrives here as 16.0.0, and trailing zeroes nobody typed are
        // not information.
        os_info::Version::Semantic(major, minor, patch) => {
            let mut number = major.to_string();
            if *minor != 0 || *patch != 0 {
                number.push_str(&format!(".{minor}"));
            }
            if *patch != 0 {
                number.push_str(&format!(".{patch}"));
            }
            format!("{name} {number}")
        }
        version => format!("{name} {version}"),
    }
}

/// Third-party licence list, read from the bundled resource.
///
/// Android keeps bundled resources inside the APK, where no file path reaches
/// them, so that build carries the list compiled in instead.
#[cfg(target_os = "android")]
#[tauri::command]
pub fn get_licenses(app: AppHandle) -> AppResult<serde_json::Value> {
    let _ = app;
    Ok(serde_json::from_str(include_str!("../resources/licenses.json"))?)
}

/// Third-party licence list, read from the bundled resource.
#[cfg(not(target_os = "android"))]
#[tauri::command]
pub fn get_licenses(app: AppHandle) -> AppResult<serde_json::Value> {
    use tauri::Manager;

    let path = app
        .path()
        .resolve("resources/licenses.json", tauri::path::BaseDirectory::Resource)
        .map_err(|err| AppError::Other(format!("could not locate the licence list: {err}")))?;
    let raw = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(&raw)?)
}

#[tauri::command]
pub fn get_app_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

/// Used by the developer panel to confirm what the temp sweep reclaimed.
#[tauri::command]
pub async fn sweep_temp_files() -> AppResult<u64> {
    blocking(|| paths::sweep_temp(0)).await
}

#[tauri::command]
pub fn provisional_download_label(request: DownloadRequest) -> String {
    downloader::provisional_label(&request)
}

#[tauri::command]
pub fn new_task_id() -> String {
    util::new_id("ui")
}
