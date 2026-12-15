import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

import type { PackageStatus } from '@/components/updates/packageMove';

import type {
  AfterQueue,
  AppErrorInfo,
  AppUpdate,
  BridgeStatus,
  CacheStats,
  ConvertFormatInfo,
  ConvertJob,
  ConvertRequest,
  ConvertStatus,
  DiagnosticsSnapshot,
  DeviceUiHint,
  DownloadRequest,
  BridgeSite,
  ExtensionFolder,
  TransferPhase,
  TransferReceipt,
  TransferStart,
  Subscription,
  SubscriptionBackfill,
  DownloadTask,
  Handoff,
  HistoryEntry,
  HistoryRange,
  LanguageCode,
  LicenseEntry,
  MediaMetadata,
  MediaProbe,
  PlatformId,
  KnownLink,
  QueueOutlook,
  Settings,
  SongCandidate,
  SubtitleQuery,
  SubtitleSearch,
  SongInfo,
  SourceContext,
  ToolInstallProgress,
  ToolKind,
  ToolUpdateCheck,
  ToolsState,
  UpdateProgress,
  ExportRequest,
  ExportState,
  FetchState,
  RangeFetchRequest,
  TimelineRequest,
  TimelineState,
} from '@/types';

/**
 * Typed wrappers around the Rust commands.
 *
 * Nothing else in the app calls `invoke` directly: keeping the boundary in one
 * file means a renamed command breaks the build here rather than at runtime in
 * a component.
 */

/** Rust returns a structured error object; anything else is a real crash. */
export function isAppError(value: unknown): value is AppErrorInfo {
  return (
    typeof value === 'object' &&
    value !== null &&
    'code' in value &&
    'title' in value &&
    'message' in value
  );
}

export function toAppError(value: unknown): AppErrorInfo {
  if (isAppError(value)) return value;
  return {
    code: 'unknown',
    title: 'Something went wrong',
    message: 'The operation could not be completed.',
    technical: value instanceof Error ? value.message : String(value),
    retryable: true,
  };
}

// -- settings --------------------------------------------------------------

export const getSettings = () => invoke<Settings>('get_settings');
/** True until settings are first saved, i.e. on the first launch after install. */
export const isFirstLaunch = () => invoke<boolean>('is_first_launch');
export const saveSettings = (settings: Settings) =>
  invoke<Settings>('save_settings', { settings });
/** Every default back, in `language` -- the one a first launch would take. */
export const resetSettings = (language?: LanguageCode) =>
  invoke<Settings>('reset_settings', { language });

// -- tools -----------------------------------------------------------------

export const getTools = () => invoke<ToolsState>('get_tools');
export const refreshTools = () => invoke<ToolsState>('refresh_tools');
export const installTool = (tool: ToolKind) => invoke<ToolsState>('install_tool', { tool });
/** Asks the tool's release page; downloads nothing. */
export const checkToolUpdate = (tool: ToolKind) =>
  invoke<ToolUpdateCheck>('check_tool_update', { tool });

// -- browser link ----------------------------------------------------------
//
// Windows only, like the bridge itself. Reading the status is cheap enough to
// poll -- Rust reads one small JSON file and stats another -- which is what the
// Connection section does while it is on screen.

export const bridgeStatus = () => invoke<BridgeStatus>('bridge_status');
export const bridgeRepair = () => invoke<BridgeStatus>('bridge_repair');
export const bridgeDisconnect = () => invoke<BridgeStatus>('bridge_disconnect');
/** Remove one site's stored session; the browser stays connected. */
export const bridgeForgetSession = (site: BridgeSite) =>
  invoke<BridgeStatus>('bridge_forget_session', { site });
/** The listener closes on success, on expiry or on `phoneTransferCancel`. */
export const phoneTransferStart = (sites: BridgeSite[]) =>
  invoke<TransferStart>('phone_transfer_start', { sites });
export const phoneTransferCancel = () => invoke<void>('phone_transfer_cancel');
/** Null when no code was shown since the app started. */
export const phoneTransferStatus = () => invoke<TransferPhase | null>('phone_transfer_status');
export const phoneTransferReceive = (code: string) =>
  invoke<TransferReceipt>('phone_transfer_receive', { code });
/** The unpacked extension's folder, brought up to this version first. */
export const extensionFolder = () => invoke<ExtensionFolder>('extension_folder');
export const openExtensionDir = () => invoke<void>('open_extension_dir');
export const revealFirefoxAddon = () => invoke<void>('reveal_firefox_addon');
/** A support paste. Carries cookie names, never their values. */
export const bridgeDiagnostics = () => invoke<string>('bridge_diagnostics');
/**
 * Every video the extension handed over since the last call, oldest first.
 * Taking them empties the inbox, so each one is answered once.
 */
export const takeHandoffs = () => invoke<Handoff[]>('take_handoffs');

// -- analysis --------------------------------------------------------------

export const detectPlatform = (url: string) => invoke<PlatformId>('detect_platform', { url });
/** `source` is the page a handed-over link played on; null for anything else. */
export const analyzeUrl = (url: string, source: SourceContext | null = null) =>
  invoke<MediaMetadata>('analyze_url', { url, source });
export const getThumbnail = (url: string) => invoke<string>('get_thumbnail', { url });

/** A song from Spotify, with the recordings it may be. `entry` picks a song of an album or playlist. */
export const songChoices = (url: string, entry: number | null = null) =>
  invoke<SongInfo>('song_choices', { url, entry });

export interface SongChoice {
  /** The song's link, or its album's or playlist's with `entry`. */
  url: string;
  entry: number | null;
  /** The recording's YouTube link. */
  choice: string;
  /** How a search described it; null for a link pasted by hand. */
  candidate: SongCandidate | null;
  /** The recording it replaces, to be left out of its matches from now on. */
  turnedDown: string | null;
  /** The download to run again with it. Without one, the song is analysed again. */
  taskId: string | null;
}

export const searchSubtitles = (query: SubtitleQuery) => invoke<SubtitleSearch>('search_subtitles', { query });

export const chooseSong = (choice: SongChoice) => invoke<MediaMetadata | null>('choose_song', { ...choice });

/**
 * What the current options would actually download.
 *
 * The metadata the UI already holds is sent back so Rust can run its real
 * selection logic; that keeps the displayed quality, container and size in
 * lockstep with the download itself.
 */
export interface PlanSummary {
  label: string;
  qualityLabel: string;
  container: string;
  needsMerge: boolean;
  needsFfmpeg: boolean;
  estimatedBytes: number | null;
  videoFormatId: string | null;
  audioFormatId: string | null;
  stageCount: number;
}

export const summarizePlan = (metadata: MediaMetadata, request: DownloadRequest) =>
  invoke<PlanSummary>('summarize_plan', { metadata, request });

// -- queue -----------------------------------------------------------------

export const listDownloads = () => invoke<DownloadTask[]>('list_downloads');
export const enqueueDownload = (request: DownloadRequest) =>
  invoke<DownloadTask>('enqueue_download', { request });

/** Every item of a gallery, or only those at `entries` (1-based) when given. */
export const enqueueGallery = (request: DownloadRequest, entries?: number[]) =>
  invoke<DownloadTask[]>('enqueue_gallery', { request, entries: entries ?? null });
export const pauseDownload = (id: string) => invoke<void>('pause_download', { id });
/** Try the line again now, for every download that is waiting for it. */
export const retryWaitingDownloads = () => invoke<void>('retry_waiting_downloads');
export const resumeDownload = (id: string) => invoke<void>('resume_download', { id });
export const cancelDownload = (id: string) => invoke<void>('cancel_download', { id });
export const retryDownload = (id: string) => invoke<void>('retry_download', { id });
export const removeDownload = (id: string) => invoke<void>('remove_download', { id });
export const pauseAllDownloads = () => invoke<void>('pause_all_downloads');
export const hostLimitCount = () => invoke<number>('host_limit_count');
export const forgetHostLimits = () => invoke<void>('forget_host_limits');
export const queueOutlook = () => invoke<QueueOutlook>('queue_outlook');
export const runOutsideSchedule = () => invoke<void>('run_outside_schedule');
export const setAfterQueue = (after: AfterQueue) => invoke<void>('set_after_queue', { after });
export const resumeAllDownloads = () => invoke<void>('resume_all_downloads');
export const clearFinishedDownloads = () => invoke<void>('clear_finished_downloads');
export const reorderDownload = (id: string, delta: number) =>
  invoke<void>('reorder_download', { id, delta });
export const setDownloadOrder = (ids: string[]) => invoke<void>('set_download_order', { ids });

// -- conversion ------------------------------------------------------------

export const convertFormats = () => invoke<ConvertFormatInfo[]>('convert_formats');
export const probeMedia = (path: string) => invoke<MediaProbe>('probe_media', { path });
export const listConversions = () => invoke<ConvertJob[]>('list_conversions');
export const enqueueConversions = (request: ConvertRequest) =>
  invoke<ConvertJob[]>('enqueue_conversions', { request });
export const cancelConversion = (id: string) => invoke<void>('cancel_conversion', { id });
export const retryConversion = (id: string) => invoke<void>('retry_conversion', { id });
export const removeConversion = (id: string) => invoke<void>('remove_conversion', { id });
export const clearFinishedConversions = () => invoke<void>('clear_finished_conversions');

// -- the editor ------------------------------------------------------------
//
// Three managers rather than one, because the three things the editor waits for
// are unrelated: a fetch and an export can be asked for in either order, and a
// timeline redraw happens constantly while both of them are idle. One shared
// state would have had cancelling either one clear the other.

export const exportState = () => invoke<ExportState>('export_state');
export const startExport = (request: ExportRequest) => invoke<void>('start_export', { request });
export const cancelExport = () => invoke<void>('cancel_export');
/**
 * The folder an export of `path` lands in when none is chosen, or null when
 * that is beside it. Only the backend knows which folders are the app's own.
 */
export const exportDefaultDir = (path: string) =>
  invoke<string | null>('export_default_dir', { path });

/**
 * Where a copied stream is actually allowed to begin, in seconds.
 *
 * Read once per opened file and only when it matters -- a lossless export is
 * the one thing that cannot land between two of these, and the timeline shows
 * the user where the cut will really fall rather than letting them find out
 * afterwards.
 */
export const mediaKeyframes = (path: string) => invoke<number[]>('media_keyframes', { path });

export const fetchState = () => invoke<FetchState>('fetch_state');
export const startRangeFetch = (request: RangeFetchRequest) =>
  invoke<void>('start_range_fetch', { request });
export const cancelRangeFetch = () => invoke<void>('cancel_range_fetch');

export const timelineState = () => invoke<TimelineState>('timeline_state');
export const requestTimeline = (request: TimelineRequest) =>
  invoke<void>('request_timeline', { request });
export const cancelTimeline = () => invoke<void>('cancel_timeline');

/**
 * One frame, as a data URI. For the files the window cannot decode: the strip
 * and the marks still work, so the editor loses the moving picture and nothing
 * else rather than becoming a lesser screen.
 */
export const frameAt = (path: string, seconds: number, height: number) =>
  invoke<string>('frame_at', { path, seconds, height });

/**
 * Let the webview read one file so a `<video>` element can play it. The asset
 * protocol starts with an empty scope, so nothing is readable until a file the
 * user picked is named here.
 */
export const allowMediaPreview = (path: string) =>
  invoke<void>('allow_media_preview', { path });

/**
 * Build (or reuse) a cached MP4 preview proxy for an animated GIF so the
 * editor's `<video>` player can play and scrub it natively.
 */
export const prepareGifPreview = (path: string) =>
  invoke<string>('prepare_gif_preview', { path });

// -- history ---------------------------------------------------------------

/** Which of the history to list, and in what order; everything, newest first, when left out. */
export interface HistoryFilter {
  kind?: 'video' | 'audio' | 'image' | null;
  platform?: PlatformId | null;
  oldestFirst?: boolean;
}

export const listHistory = (query?: string, limit?: number, offset?: number, filter?: HistoryFilter) =>
  invoke<HistoryEntry[]>('list_history', { query, limit, offset, filter });
/** The sites the history holds something from. */
export const historyPlatforms = () => invoke<PlatformId[]>('history_platforms');
/** How many entries `range` holds; the whole history when it is left out. */
export const countHistory = (range?: HistoryRange) => invoke<number>('count_history', { range });
export const deleteHistoryEntry = (id: number) => invoke<void>('delete_history_entry', { id });
/** Take `range` out of the history -- the list only, never the files -- and say how many went. */
export const clearHistory = (range?: HistoryRange) => invoke<number>('clear_history', { range });

// -- misc ------------------------------------------------------------------

export const pathExists = (path: string) => invoke<boolean>('path_exists', { path });
export const previewFilename = (template: string) =>
  invoke<string>('preview_filename', { template });
export const cacheStats = () => invoke<CacheStats>('cache_stats');
export const clearCache = () => invoke<void>('clear_cache');
export const getDiagnostics = () => invoke<DiagnosticsSnapshot>('get_diagnostics');
export const getLicenses = () => invoke<{ packages: LicenseEntry[] }>('get_licenses');
export const sweepTempFiles = () => invoke<number>('sweep_temp_files');

// -- finished files --------------------------------------------------------
//
// On every platform, and only through these: the page may not open a path
// itself (see `files` in the backend), since the scope that would let it would
// let it start any program on the disk. Those given a path reject with code
// `fileMissing` when the file is no longer where it was saved.

export const openFile = (path: string) => invoke<void>('open_file', { path });
/** Selects it in its folder; a phone opens its Downloads view instead. */
export const revealFile = (path: string) => invoke<void>('reveal_file', { path });
export const findDownloaded = (urls: string[]) => invoke<KnownLink[]>('find_downloaded', { urls });
/** The system's share sheet: Windows' own, or Android's chooser. */
export const shareFile = (path: string) => invoke<void>('share_file', { path });
/** Resolves when the file is there to be shared. */
export const checkShareable = (path: string) => invoke<void>('check_shareable', { path });
/** Puts the file itself on the clipboard. */
export const copyFile = (path: string) => invoke<void>('copy_file', { path });
export type ShareTarget = 'whatsapp' | 'telegram' | 'discord';
/** Copies the file and opens the app, or its web page, to paste it into. */
export const shareTo = (path: string, target: ShareTarget) =>
  invoke<void>('share_to', { path, target });
/** The desktop's logs folder, with the current log selected in it. */
export const openLogDir = () => invoke<void>('open_log_dir');
/** The folder in the settings, opened in the system's file manager (desktop). */
export const openDownloadDir = () => invoke<void>('open_download_dir');

// -- mobile platform -------------------------------------------------------
//
// Only called on Android (see `IS_MOBILE`); the desktop has plugin APIs for
// the same jobs, or has no such job.

/** The app's page in the system settings, where its network access is allowed. */
export const platformOpenAppSettings = () => invoke<void>('platform_open_app_settings');
/** `images` adds photos to the picker, which the converter takes and the editor does not. */
export const platformPickMediaFiles = (images = false) =>
  invoke<string[]>('platform_pick_media_files', { images });
export const platformSetSystemBars = (dark: boolean, color?: string) =>
  invoke<void>('platform_set_system_bars', { dark, color: color ?? null });
export const platformDeviceUiHint = () => invoke<DeviceUiHint | null>('platform_device_ui_hint');
export const platformHaptic = (kind: 'tick' | 'click' | 'confirm' = 'tick') =>
  invoke<void>('platform_haptic', { kind });
/** Holds the screen upright, or lets it turn again; a tablet is never held. */
export const platformSetPortraitLock = (locked: boolean) =>
  invoke<void>('platform_set_portrait_lock', { locked });
export const platformTakeSharedText = () => invoke<string | null>('platform_take_shared_text');
export const platformPackageStatus = () => invoke<PackageStatus | null>('platform_package_status');
export const platformOpenPackage = (name: string) => invoke<void>('platform_open_package', { name });
export const platformUninstallPackage = (name: string) => invoke<void>('platform_uninstall_package', { name });

/** Dispatched by the Android side when a link is shared into a running app. */
export const SHARED_TEXT_EVENT = 'ud-shared-text';

// -- app updates -----------------------------------------------------------

/** A newer build, or null when this one is current or never updates itself. */
export const checkAppUpdate = () => invoke<AppUpdate | null>('check_app_update');
/**
 * Downloads the build. On the phone this resolves once the system installer
 * has been opened on it; on the desktop, once the installer is staged and
 * verified, which changes nothing until `applyAppUpdate`.
 */
export const installAppUpdate = (update: AppUpdate) =>
  invoke<void>('install_app_update', { update });
/** Desktop only. Starts the staged installer and exits the app. */
export const applyAppUpdate = (update: AppUpdate) =>
  invoke<void>('apply_app_update', { update });
/** The commit this build was made from; empty when it was built outside git. */
export const getBuildCommit = () => invoke<string>('get_build_commit');

// -- events ----------------------------------------------------------------

export const EVENTS = {
  progress: 'download://progress',
  queueChanged: 'download://changed',
  queueOutlook: 'download://outlook',
  toolProgress: 'tools://progress',
  toolsChanged: 'tools://changed',
  settingsChanged: 'settings://changed',
  bridgeChanged: 'bridge://changed',
  transferChanged: 'transfer://changed',
  handoff: 'bridge://handoff',
  convertChanged: 'convert://changed',
  convertProgress: 'convert://progress',
  exportChanged: 'editor://export',
  fetchChanged: 'editor://fetch',
  timelineChanged: 'editor://timeline',
  updateProgress: 'update://progress',
  navigate: 'navigate',
  subscriptionsChanged: 'subscriptions://changed',
} as const;

export interface ProgressEvent {
  id: string;
  status: DownloadTask['status'];
  progress: DownloadTask['progress'];
  outputPath: string | null;
  error: AppErrorInfo | null;
}

export function onProgress(handler: (event: ProgressEvent) => void): Promise<UnlistenFn> {
  return listen<ProgressEvent>(EVENTS.progress, (event) => handler(event.payload));
}

export function onQueueChanged(handler: (tasks: DownloadTask[]) => void): Promise<UnlistenFn> {
  return listen<DownloadTask[]>(EVENTS.queueChanged, (event) => handler(event.payload));
}

export function onQueueOutlook(handler: (outlook: QueueOutlook) => void): Promise<UnlistenFn> {
  return listen<QueueOutlook>(EVENTS.queueOutlook, (event) => handler(event.payload));
}

export function onToolProgress(
  handler: (progress: ToolInstallProgress) => void,
): Promise<UnlistenFn> {
  return listen<ToolInstallProgress>(EVENTS.toolProgress, (event) => handler(event.payload));
}

export function onToolsChanged(handler: (tools: ToolsState) => void): Promise<UnlistenFn> {
  return listen<ToolsState>(EVENTS.toolsChanged, (event) => handler(event.payload));
}

export function onSettingsChanged(handler: (settings: Settings) => void): Promise<UnlistenFn> {
  return listen<Settings>(EVENTS.settingsChanged, (event) => handler(event.payload));
}

/**
 * The browser link changed. The event carries nothing on purpose: the state it
 * announces is written by two processes, so the only trustworthy version is the
 * one a fresh `bridgeStatus()` reads back.
 */
export function onBridgeChanged(handler: () => void): Promise<UnlistenFn> {
  return listen(EVENTS.bridgeChanged, () => handler());
}

/** Carries nothing; ask `phoneTransferStatus`. */
export function onTransferChanged(handler: () => void): Promise<UnlistenFn> {
  return listen(EVENTS.transferChanged, () => handler());
}

/**
 * The extension handed over a video while the app was running. Like the event
 * above it carries nothing: the handoffs wait in the inbox, and `takeHandoffs`
 * is what collects them.
 */
export function onHandoff(handler: () => void): Promise<UnlistenFn> {
  return listen(EVENTS.handoff, () => handler());
}

export interface ConvertProgressEvent {
  id: string;
  status: ConvertStatus;
  percent: number | null;
  outputPath: string | null;
  outputSizeBytes: number | null;
  streamCopied: boolean;
  error: AppErrorInfo | null;
}

// -- subscriptions -----------------------------------------------------------

export interface SubscriptionChange {
  enabled?: boolean;
  skipShorts?: boolean;
  mode?: 'video' | 'audio';
}

export const listSubscriptions = () => invoke<Subscription[]>('list_subscriptions');
export const addSubscription = (request: DownloadRequest, backfill: SubscriptionBackfill, skipShorts: boolean) =>
  invoke<Subscription>('add_subscription', { request, backfill, skipShorts });
export const updateSubscription = (id: number, change: SubscriptionChange) =>
  invoke<Subscription>('update_subscription', { id, change });
export const removeSubscription = (id: number) => invoke<void>('remove_subscription', { id });
/** Read every followed list now, due or not. */
export const checkSubscriptions = () => invoke<void>('check_subscriptions');

export function onSubscriptionsChanged(handler: () => void): Promise<UnlistenFn> {
  return listen(EVENTS.subscriptionsChanged, () => handler());
}

export function onConvertChanged(handler: (jobs: ConvertJob[]) => void): Promise<UnlistenFn> {
  return listen<ConvertJob[]>(EVENTS.convertChanged, (event) => handler(event.payload));
}

export function onExportChanged(handler: (state: ExportState) => void): Promise<UnlistenFn> {
  return listen<ExportState>(EVENTS.exportChanged, (event) => handler(event.payload));
}

export function onFetchChanged(handler: (state: FetchState) => void): Promise<UnlistenFn> {
  return listen<FetchState>(EVENTS.fetchChanged, (event) => handler(event.payload));
}

export function onTimelineChanged(
  handler: (state: TimelineState) => void,
): Promise<UnlistenFn> {
  return listen<TimelineState>(EVENTS.timelineChanged, (event) => handler(event.payload));
}

export function onConvertProgress(
  handler: (event: ConvertProgressEvent) => void,
): Promise<UnlistenFn> {
  return listen<ConvertProgressEvent>(EVENTS.convertProgress, (event) => handler(event.payload));
}

export function onUpdateProgress(
  handler: (progress: UpdateProgress) => void,
): Promise<UnlistenFn> {
  return listen<UpdateProgress>(EVENTS.updateProgress, (event) => handler(event.payload));
}

export function onNavigate(handler: (route: string) => void): Promise<UnlistenFn> {
  return listen<string>(EVENTS.navigate, (event) => handler(event.payload));
}
