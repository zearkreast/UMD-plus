/**
 * The contract between the React layer and the Rust core.
 *
 * Every shape here has a `#[serde(rename_all = "camelCase")]` counterpart in
 * `src-tauri/src/model.rs`. Changing one side without the other is a bug; the
 * type names are deliberately identical to make the pairing easy to check.
 */

export type PlatformId =
  | 'youtube'
  | 'tiktok'
  | 'instagram'
  | 'twitter'
  | 'threads'
  | 'reddit'
  | 'facebook'
  | 'twitch'
  | 'pinterest'
  | 'vimeo'
  | 'dailymotion'
  | 'soundcloud'
  | 'spotify'
  | 'direct'
  | 'generic'
  | 'unknown';

export type MediaKind = 'video' | 'audio' | 'image' | 'gallery';

export type FormatKind = 'muxed' | 'video' | 'audio' | 'image';

/**
 * Whether a watermark-free download is actually obtainable for this media.
 * The app never strips a watermark itself -- it only reports whether the
 * source offers a clean rendition.
 */
export type WatermarkSupport = 'notApplicable' | 'cleanAvailable' | 'watermarkedOnly';

export interface MediaFormat {
  id: string;
  kind: FormatKind;
  container: string;
  protocol: string;
  hasVideo: boolean;
  hasAudio: boolean;
  width: number | null;
  height: number | null;
  fps: number | null;
  vcodec: string | null;
  acodec: string | null;
  /** kbps, as reported by the source. */
  tbr: number | null;
  vbr: number | null;
  abr: number | null;
  /** Exact size when the source reports one. */
  filesize: number | null;
  /** Source's own estimate, used only when `filesize` is absent. */
  filesizeApprox: number | null;
  /** Short human label: "1080p", "320 kbps", "2160x2160". */
  qualityLabel: string;
  /** True/false when known; null when the source does not say. */
  watermarked: boolean | null;
  note: string | null;
  /** Set when the stream must be fetched through the external engine. */
  needsEngineDownload: boolean;
  /** The language its sound is spoken in, when the source says. */
  language?: string | null;
  /** How the source ranks that language; the original ranks highest. */
  languagePreference?: number | null;
}

export interface MediaMetadata {
  url: string;
  canonicalUrl: string;
  platform: PlatformId;
  platformLabel: string;
  providerId: string;
  mediaKind: MediaKind;
  title: string;
  creator: string | null;
  description: string | null;
  thumbnailUrl: string | null;
  durationSec: number | null;
  viewCount: number | null;
  likeCount: number | null;
  uploadDate: string | null;
  isLive: boolean;
  formats: MediaFormat[];
  /** Populated for carousels, galleries and playlists. */
  entryCount: number | null;
  watermarkSupport: WatermarkSupport;
  /**
   * Whether this link can hand over just a slice of itself. Decided by the
   * backend from the protocol of the streams it would actually fetch, never by
   * a list of site names written down a second time over here.
   */
  rangeFetchable: boolean;
  /** Non-fatal notes worth surfacing, already localised keys where possible. */
  warnings: string[];
  /** The songs of an album or playlist, to list and pick from. Empty otherwise. */
  tracks: TrackSummary[];
  /** The items of a carousel or gallery, to show and pick from. Empty otherwise. */
  items: GalleryItem[];
  /**
   * A playlist or channel, read as a list of links: `formats` is empty, `tracks`
   * lists it, and the choices made apply to every item.
   */
  listing?: boolean;
  /** The list a link to one video also names. */
  listUrl?: string | null;
  /** The subtitles it offers. */
  subtitles?: SubtitleTrack[];
  /** How many chapters the source marks. */
  chapterCount?: number;
  /** A song shared from a music service, and the recording found for it. */
  song?: SongInfo | null;
}

/** A song as the music service describes it; see `MusicTags` in `model.rs`. */
export interface SongInfo {
  title: string;
  artists: string[];
  album: string | null;
  albumArtist: string | null;
  trackNumber: number | null;
  discNumber: number | null;
  releaseDate: string | null;
  durationSec: number | null;
  coverUrl: string | null;
  isrc: string | null;
  label: string | null;
  pageUrl: string;
  collection: string | null;
  streamPage: string | null;
  matched: SongCandidate | null;
  candidates: SongCandidate[];
  /** Looked for, and nothing good enough was found. */
  notFound: boolean;
}

/** A recording on YouTube that may be a song. */
export interface SongCandidate {
  url: string;
  videoId: string;
  title: string;
  artists: string;
  album: string | null;
  durationSec: number | null;
  thumbnailUrl: string | null;
  /** The song as the label published it, or an upload of it. */
  kind: 'song' | 'video';
  confidence: MatchConfidence;
}

export type SubtitleSource = 'openSubtitles' | 'subdl';

/** Subtitles picked from a subtitle site; see `ExternalSubtitle` in `model.rs`. */
export interface ExternalSubtitle {
  source: SubtitleSource;
  id: string;
  language: string;
  episode?: number | null;
}

export interface SubtitleQuery {
  query: string;
  year: number | null;
  season: number | null;
  episode: number | null;
  /** ISO 639-1, as `tr`. */
  language: string;
}

export interface SubtitleHit {
  subtitle: ExternalSubtitle;
  /** The release it was timed to. */
  release: string;
  title: string | null;
  year: number | null;
  season: number | null;
  episode: number | null;
  downloads: number | null;
  trusted: boolean;
  /** Translated by a machine rather than a person. */
  machine: boolean;
  hearingImpaired: boolean;
}

export interface SubtitleSearch {
  hits: SubtitleHit[];
  failures: { source: SubtitleSource; message: string }[];
}

export type LyricsMode = 'off' | 'embed' | 'file' | 'both';

export type MatchConfidence = 'guess' | 'likely' | 'exact' | 'picked';

/** One language of subtitles a video offers. */
export interface SubtitleTrack {
  language: string;
  name: string | null;
  /** Speech recognition or machine translation rather than a person. */
  automatic: boolean;
  /** Set when a page named the file: the app fetches it, not the engine. */
  url?: string | null;
}

/** One song of an album or playlist. */
export interface TrackSummary {
  /** 1-based; the position a download request names it by. */
  position: number;
  title: string;
  artists: string;
  durationSec: number | null;
  /** Its own address, for an item that has one. */
  url?: string | null;
}

/** A link the app has met before. */
export interface KnownLink {
  url: string;
  /** Waiting or running right now, rather than finished. */
  queued: boolean;
  /** The finished file, which is still there. */
  filePath: string | null;
  downloadedAt: number | null;
}

/** One item of a carousel or gallery, for the grid it is picked from. */
export interface GalleryItem {
  /** 1-based; the position a download request names it by. */
  position: number;
  /** 'image' or 'video' ('audio' in a set of songs); never 'gallery'. */
  kind: MediaKind;
  thumbnailUrl: string | null;
  durationSec: number | null;
}

export type DownloadMode = 'video' | 'audio' | 'image';

export type QualityPreference =
  | { type: 'best' }
  | { type: 'auto' }
  | { type: 'maxHeight'; height: number }
  | { type: 'audioBitrate'; kbps: number };

export type WatermarkPreference = 'any' | 'cleanOnly';

export interface DownloadRequest {
  url: string;
  mode: DownloadMode;
  quality: QualityPreference;
  /** Explicit stream ids, set by the advanced format selector. */
  videoFormatId: string | null;
  audioFormatId: string | null;
  /** Target container. Null means "keep whatever the source gives". */
  container: string | null;
  watermark: WatermarkPreference;
  outputDir: string | null;
  /** Carried through so the queue can render before metadata is re-fetched. */
  title: string | null;
  thumbnailUrl: string | null;
  platform: PlatformId | null;
  /**
   * 1-based position of one item of a carousel or gallery; null for the link
   * as a whole. Set by the backend when it queues a gallery item by item.
   */
  entry?: number | null;
  /** The sound track's language, where there are several. Null: the original. */
  audioLanguage?: string | null;
  /** The list it was queued from, which names the folder it lands in. */
  collection?: string | null;
  /** The subtitles to fetch with a video. Null: none. */
  subtitleLanguage?: string | null;
  /** Write them into the video rather than beside it. */
  embedSubtitles?: boolean;
  /** The subtitles and not the video: one file, named as the video would be. */
  subtitlesOnly?: boolean;
  /** Subtitles picked from a subtitle site, in place of the video's own. */
  externalSubtitle?: ExternalSubtitle | null;
  /** Also write each chapter as a file of its own, in a folder beside it. */
  splitChapters?: boolean;
  /**
   * The page a link was found on, for a link the browser extension handed
   * over. Null for everything else: a link pasted into Home needs no headers.
   */
  source?: SourceContext | null;
  /**
   * How many connections a file may be split over. Null: automatic, a few
   * and more while they help. 1 keeps it to one.
   */
  connections?: number | null;
}

/**
 * What the browser knew about a link when it was handed over: the page it
 * played on and the headers it was fetched with. A stream's server often
 * answers only a request that looks like the player's own, so the backend
 * sends these with every request it makes for the link.
 */
export interface SourceContext {
  pageUrl?: string | null;
  referer?: string | null;
  /** Only for a link the page fetched by script, where the browser sends one. */
  origin?: string | null;
  userAgent?: string | null;
  /** What the page's player was answered, for playlists no one can re-read. */
  playlists?: CapturedPlaylist[];
  /** The file the browser showed for a picked post, taken if the post fails. */
  fallbackUrl?: string | null;
  /** Subtitles the page's player loaded, as the browser received them. */
  subtitles?: CapturedSubtitle[];
}

/** One playlist as the browser received it. */
export interface CapturedPlaylist {
  url: string;
  text: string;
}

/** One subtitle file as the page's player received it: WebVTT. */
export interface CapturedSubtitle {
  url: string;
  text: string;
  lang: string;
  label: string;
}

/**
 * A video the browser extension handed over, waiting in the bridge's inbox
 * until `take_handoffs` collects it. The extension sends what the page showed;
 * the native host checked it before writing it down.
 *
 * The one shape here whose counterpart is not in `model.rs`: it is
 * `bridge::handoff::Handoff`, beside the inbox it is read from.
 */
export interface Handoff {
  url: string;
  /** What the extension took it for. Anything else arrives as 'page'. */
  kind: HandoffKind;
  title: string | null;
  /** The tab's address, not the link's. */
  pageUrl: string | null;
  referer: string | null;
  origin: string | null;
  userAgent: string | null;
  thumbnail: string | null;
  playlists?: CapturedPlaylist[];
  subtitles?: CapturedSubtitle[];
  /** The file the picked element showed, for a post the app cannot read. */
  fallback?: string;
  /** Pressed as Subtitles in the popup: Home opens set to fetch only them. */
  subtitlesOnly?: boolean;
  /** Seconds since the epoch, stamped by the host. */
  receivedAt: number;
}

/**
 * 'page' is a site the app knows, handed over by its address; 'stream' an HLS
 * or DASH manifest; 'video' and 'audio' a file the page played; 'image' a
 * picture the user picked on the page.
 */
export type HandoffKind = 'page' | 'stream' | 'video' | 'audio' | 'image';

/** What to do when nothing is left to download. Lasts until it is done. */
export type AfterQueue = 'nothing' | 'quit' | 'sleep' | 'shutdown';

/** What the queue is waiting for and what comes after it. */
export interface QueueOutlook {
  /** When the schedule next lets the queue run, while it is keeping it back. */
  heldUntil: string | null;
  after: AfterQueue;
  /** Seconds until `after` happens, once it has begun. */
  countdown: number | null;
}

export type DownloadStatus =
  | 'queued'
  | 'preparing'
  | 'downloading'
  | 'processing'
  | 'paused'
  | 'completed'
  | 'failed'
  | 'canceled';

export type DownloadStage =
  | 'waiting'
  | 'resolving'
  | 'video'
  | 'audio'
  | 'image'
  | 'merging'
  | 'converting'
  | 'finalizing'
  | 'done';

export interface DownloadProgress {
  receivedBytes: number;
  totalBytes: number | null;
  /** 0..100. Null while the total is still unknown. */
  percent: number | null;
  /** Smoothed bytes/sec -- see `speed.rs`; not a raw per-tick delta. */
  speedBps: number;
  etaSec: number | null;
  stage: DownloadStage;
  /** 1-based, for "step 2 of 3" style copy on multi-stream downloads. */
  stageIndex: number;
  stageCount: number;
  resumable: boolean;
  /**
   * The pieces of a transfer split over several connections, in file order;
   * absent for one fetched over a single connection or by the engine. Offsets
   * are into the current stage's stream.
   */
  segments?: SegmentProgress[];
  /** How many pieces of a fragmented stream (HLS, DASH) the engine fetches at once. */
  fragmentsAtOnce?: number | null;
  /**
   * Set while the line is down and the download waits for it: when it tries
   * again, in milliseconds since the epoch.
   */
  waitingForNetwork?: number | null;
  /** The wait is for Wi-Fi: the phone is on mobile data and keeps off it. */
  waitingForWifi?: boolean;
}

/** One piece of a split transfer: `[start, end)`, the first `received` bytes on disk. */
export interface SegmentProgress {
  start: number;
  end: number;
  received: number;
  /** A connection is filling it right now. */
  active: boolean;
}

/** A user-facing failure. `technical` is only shown behind "View details". */
export interface AppErrorInfo {
  code: string;
  title: string;
  message: string;
  technical: string | null;
  retryable: boolean;
}

export interface DownloadTask {
  id: string;
  url: string;
  title: string;
  platform: PlatformId;
  thumbnailUrl: string | null;
  status: DownloadStatus;
  progress: DownloadProgress;
  /** Short description of the chosen output, e.g. "1080p - MP4". */
  formatLabel: string;
  outputPath: string | null;
  error: AppErrorInfo | null;
  createdAt: number;
  startedAt: number | null;
  completedAt: number | null;
  attempt: number;
  request: DownloadRequest;
}

export interface HistoryEntry {
  id: number;
  url: string;
  title: string;
  platform: PlatformId;
  thumbnailUrl: string | null;
  filePath: string;
  fileExists: boolean;
  container: string;
  qualityLabel: string;
  fileSize: number | null;
  createdAt: number;
  status: 'completed' | 'failed';
  request: DownloadRequest | null;
}

/**
 * How far back clearing the history reaches: the last 24 hours, the last 7
 * days, or all of it. Rolling windows, which the backend measures on the clock
 * that stamped each entry (see `HistoryRange` in model.rs).
 */
export type HistoryRange = 'day' | 'week' | 'all';

// -- conversion ------------------------------------------------------------

/** What a target format produces: a film, a sound, an animated GIF or a picture. */
export type ConvertKind = 'video' | 'audio' | 'gif' | 'image';

export type ConvertStatus = 'queued' | 'running' | 'completed' | 'failed' | 'canceled';

/** One entry in the catalogue of targets the backend will accept. */
export interface ConvertFormatInfo {
  id: string;
  kind: ConvertKind;
  /** Whether a quality or a bitrate can be chosen for it; lossless and
   *  single-rate formats have nothing to choose. */
  tunable: boolean;
}

/** What a local file actually contains, read before anything is offered for it. */
export interface MediaProbe {
  path: string;
  fileName: string;
  container: string;
  sizeBytes: number;
  durationSec: number | null;
  width: number | null;
  height: number | null;
  fps: number | null;
  /**
   * The video stream's own duration, which is not always the container's: a
   * file can carry 26 seconds of audio over 20 seconds of picture, and a
   * filmstrip cut to the container's length ends in black cells.
   */
  videoDurationSec: number | null;
  /**
   * The pixel's own shape, when the source does not use square ones. A 720x576
   * frame with a 64:45 pixel is a 16:9 picture, and anything that measures it
   * by its stored size alone is measuring the wrong rectangle.
   */
  pixelAspect: number | null;
  videoCodec: string | null;
  audioCodec: string | null;
  audioBitrateKbps: number | null;
  hasVideo: boolean;
  hasAudio: boolean;
  /** A single picture rather than a film: a photo, or a GIF of one frame. */
  still: boolean;
}

/**
 * What a conversion may do to the picture. `original` repackages whenever the
 * target can hold the source, and is lossless or as near as the format goes
 * when it cannot.
 */
export type ConvertQuality = 'original' | 'high' | 'balanced' | 'small';

export interface ConvertOptions {
  targetFormat: string;
  /** Null means "beside the source file". */
  outputDir: string | null;
  quality: ConvertQuality;
  /** Downscale cap for a video, in pixels of height. Null keeps the source resolution. */
  maxHeight: number | null;
  /** Downscale cap for a GIF or a picture, in pixels of its longer side. */
  maxSide: number | null;
  /** Frame rate for a video or a GIF. Null keeps the source's. */
  fps: number | null;
  audioBitrateKbps: number | null;
  /** The most a converted video may weigh, in megabytes. Null: no limit. */
  targetSizeMb?: number | null;
}

/** What is done with what a list already holds when it is followed. */
export type SubscriptionBackfill = 'none' | 'top' | 'all';

/** A channel or a list the user follows. */
export interface Subscription {
  id: number;
  url: string;
  title: string;
  platform: PlatformId;
  thumbnailUrl: string | null;
  enabled: boolean;
  skipShorts: boolean;
  createdAt: number;
  lastCheckedAt: number | null;
  /** How many new items the latest reading queued. */
  lastFound: number;
  lastError: string | null;
  failures: number;
  /** The options each new item downloads with. */
  template: DownloadRequest;
}

export interface ConvertRequest {
  inputPaths: string[];
  options: ConvertOptions;
}

export interface ConvertJob {
  id: string;
  inputPath: string;
  inputName: string;
  inputSizeBytes: number;
  outputPath: string | null;
  outputSizeBytes: number | null;
  kind: ConvertKind;
  status: ConvertStatus;
  /** 0..100 while running; null when the duration could not be read. */
  percent: number | null;
  durationSec: number | null;
  /** True when the file was repackaged rather than re-encoded. */
  streamCopied: boolean;
  error: AppErrorInfo | null;
  createdAt: number;
  startedAt: number | null;
  completedAt: number | null;
  options: ConvertOptions;
}

// -- the editor ------------------------------------------------------------

/** One kept piece of the source, in seconds from its start. */
export interface EditSegment {
  startSec: number;
  endSec: number;
}

/**
 * The shape of the exported frame. `source` is not a ratio but the absence of
 * one: the frame is left exactly as it was found, which is the only setting a
 * lossless export can hold.
 */
export type AspectRatio = 'source' | '16:9' | '9:16' | '16:10' | '4:3' | '1:1';

/** What happens to a frame that is not the shape it is being poured into. */
export type FrameFit = 'fill' | 'fit';

/**
 * The root of every other export decision.
 *
 * `lossless` copies the streams through untouched -- seconds rather than
 * minutes, and the picture bit-for-bit the original -- but a copied video
 * stream can only begin at a keyframe, and nothing about the frame can change.
 * `reencode` decodes and encodes again, which is what buys a different shape,
 * rate, size or codec, and what makes a cut land on the frame it was asked for.
 */
export type ExportMode = 'lossless' | 'reencode';

export type VideoCodec = 'h264' | 'h265' | 'vp9' | 'av1';
export type AudioCodec = 'aac' | 'opus' | 'mp3' | 'flac';
export type ExportQuality = 'maximum' | 'high' | 'balanced' | 'small';

export interface ExportOptions {
  mode: ExportMode;
  /**
   * Target container, lowercased and without the dot: mp4, mkv, webm, mov, or
   * one of `AUDIO_CONTAINERS` for the sound alone.
   */
  container: string;
  videoCodec: VideoCodec;
  quality: ExportQuality;
  /**
   * Target average video bitrate in kbps. Null encodes to the quality preset
   * (constant quality) instead. Re-encode only; a lossless copy ignores it.
   */
  videoBitrateKbps: number | null;
  /** Null keeps the source's rate. */
  fps: number | null;
  /** Cap in pixels of height. Null keeps the source's resolution. */
  maxHeight: number | null;
  aspect: AspectRatio;
  fit: FrameFit;
  /** Drop the audio entirely rather than encode it. */
  mute: boolean;
  /** Linear gain on the audio: 1 leaves it as it is, 0 to 2 is 0 to 200 %. */
  volume: number;
  audioCodec: AudioCodec;
  audioBitrateKbps: number | null;
  /** Map an HDR source down to Rec. 709 instead of letting it wash out. */
  toneMapSdr: boolean;
  hardware: boolean;
  /**
   * A file whose sound goes under the picture, from the export's first frame
   * to its last, across the joins. `mute` drops the source's own and keeps this.
   */
  soundPath: string | null;
  /** Linear gain on that sound, on the same scale as `volume`. */
  soundVolume: number;
  /** Seconds the sound rises at the start and falls at the end. Sound-only exports. */
  fadeInSec: number;
  fadeOutSec: number;
  /** Even the loudness out to a steady level. Sound-only exports. */
  normalize: boolean;
}

/** Containers that hold the sound alone, each written in its own codec. */
export const AUDIO_CONTAINERS = ['mp3', 'm4a', 'opus', 'flac', 'wav'] as const;

export function isAudioContainer(container: string): boolean {
  return (AUDIO_CONTAINERS as readonly string[]).includes(container);
}

export function isGifContainer(container: string): boolean {
  return container === 'gif';
}

export interface ExportRequest {
  inputPath: string;
  /** In order, and non-overlapping. They are joined into one file. */
  segments: EditSegment[];
  options: ExportOptions;
  /**
   * Null means beside the source file -- unless the source is one of the app's
   * own files, which is every source on a phone and, on the desktop, a clip
   * fetched from a link into the app's temporary folder. Those go to the
   * download folder instead; `exportDefaultDir` says which, for the inspector.
   */
  outputDir: string | null;
}

export type ExportStatus = 'idle' | 'running' | 'completed' | 'failed' | 'canceled';

/** There is only ever one export, so this is a state rather than a list. */
export interface ExportState {
  status: ExportStatus;
  /** 0..100 while running; null once it is not. */
  percent: number | null;
  outputPath: string | null;
  error: AppErrorInfo | null;
}

// -- fetching a range off a link -------------------------------------------

export interface RangeFetchRequest {
  url: string;
  /** Null for the whole video; both are set together or not at all. */
  startSec: number | null;
  endSec: number | null;
  /** Cap the rendition's height, so a 4K source does not land as a 4K file. */
  maxHeight: number | null;
  /**
   * Re-encode at the cuts so the fetch begins on the frame that was asked for.
   * Costs roughly twice the time; without it the fetch starts at the keyframe
   * at or before the mark, which the editor can tidy up afterwards anyway.
   */
  exact: boolean;
  /** Null means the app's own temporary folder, which the editor then opens. */
  outputDir: string | null;
}

export type FetchStatus =
  | 'idle'
  | 'resolving'
  | 'fetching'
  | 'completed'
  | 'failed'
  | 'canceled';

export interface FetchState {
  status: FetchStatus;
  /**
   * 0..100 when the source reports enough to say. Null is not zero: a ranged
   * fetch through the engine reports nothing until it is over, and a bar that
   * sits at 0 for a minute is a lie a spinner would not tell.
   */
  percent: number | null;
  receivedBytes: number;
  title: string | null;
  outputPath: string | null;
  error: AppErrorInfo | null;
}

// -- what the timeline draws -----------------------------------------------

export type TimelineKind = 'waveform' | 'filmstrip';

export interface TimelineRequest {
  path: string;
  kind: TimelineKind;
  /** The window to read. Null start and length mean the whole file. */
  startSec: number | null;
  lengthSec: number | null;
  /** Buckets for a waveform, cells for a filmstrip. */
  count: number;
  /** Filmstrip only: the height of one cell, in device pixels. */
  cellHeight: number | null;
  /**
   * Echoed back untouched in the state. A zoom gesture supersedes the one
   * before it, and without this the slower answer would paint over the newer.
   */
  token: number;
}

export interface WaveformData {
  buckets: number;
  startSec: number;
  lengthSec: number;
  /**
   * Base64 of `2 * buckets` bytes: the minimum and maximum sample of each
   * bucket, interleaved, with 128 as silence. A JSON array of floats carries
   * the same information at nine times the size.
   */
  peaks: string;
}

export interface FilmstripData {
  /** Cells in the whole strip, which is `chunkFrames * chunks.length`. */
  frames: number;
  chunkFrames: number;
  cellWidth: number;
  cellHeight: number;
  startSec: number;
  lengthSec: number;
  /**
   * Tiled sprites, in order, each holding `chunkFrames` cells. They arrive one
   * at a time so the strip fills from the left rather than appearing at once.
   */
  chunks: string[];
}

/**
 * What the backend has drawn for the file the editor currently has open.
 *
 * `token` is echoed from the request: a zoom gesture supersedes the one before
 * it, and without this the slower answer would paint over the newer one.
 */
export interface TimelineState {
  path: string | null;
  token: number;
  working: boolean;
  waveform: WaveformData | null;
  filmstrip: FilmstripData | null;
  error: AppErrorInfo | null;
}

export type ThemePreference = 'dark' | 'light' | 'system';
export type UiStyle = 'standard' | 'hyperOs' | 'oneUi';
export type AccentColor = 'orange' | 'blue' | 'emerald' | 'violet' | 'rose' | 'cyan' | 'gray';
export type AppIcon = 'default' | 'blue' | 'emerald' | 'violet' | 'rose' | 'cyan' | 'graphite';
export type LanguageCode = 'en' | 'tr';

export interface DeviceUiHint {
  recommended: Exclude<UiStyle, 'standard'> | null;
  osName: string | null;
  supportsBlur: boolean;
}

export interface Settings {
  // General
  startWithWindows: boolean;
  minimizeToTray: boolean;
  closeToTray: boolean;
  clipboardMonitoring: boolean;
  notificationsEnabled: boolean;
  notifyOnComplete: boolean;
  notifyOnError: boolean;
  /** Promote ongoing Android downloads to HyperIsland / live status-bar pill. */
  hyperIsland?: boolean;
  /**
   * Look for a newer build by itself: the desktop fetches and installs it,
   * the phone offers it. Off, only the About page's check does anything.
   */
  autoUpdate: boolean;
  /** Carry on with the queue when the app opens, rather than bring it back paused. */
  resumeOnLaunch: boolean;
  /**
   * A link the browser extension or another app sends goes straight into the
   * queue with the default options, without opening on Home first.
   */
  quickDownload: boolean;
  sessionFirst: boolean;
  /** Keep a download's cover as a picture beside it. */
  saveCover: boolean;
  /** Where a song's lyrics from LRCLIB go. */
  lyrics?: LyricsMode;
  /** Show the OpenSubtitles / SubDL search option on video downloads. */
  subtitleSearchEnabled?: boolean;
  /** Keys for the subtitle sites; empty leaves a site out. */
  opensubtitlesApiKey?: string;
  opensubtitlesUsername?: string;
  opensubtitlesPassword?: string;
  subdlApiKey?: string;
  /** On a phone, start downloads only off mobile data. */
  wifiOnly: boolean;
  /** Take the parts SponsorBlock marks out of a YouTube download. */
  skipSponsors: boolean;
  /** How often each followed list is read again, in hours. */
  subscriptionIntervalHours: number;
  /** New items of a followed list start by themselves; off, they wait paused. */
  subscriptionAutoDownload: boolean;
  subscriptionNotify: boolean;
  /** Windows' share sheet instead of the app's own dialog. Desktop only. */
  useSystemShare: boolean;

  // Downloads
  downloadDir: string;
  defaultMode: DownloadMode;
  defaultQuality: QualityPreference;
  defaultContainer: string | null;
  maxConcurrentDownloads: number;
  autoRetryCount: number;
  filenameTemplate: string;
  /** Connections one download may open on a host that allows splitting. */
  connectionsPerDownload: number;
  /** Write tags, a cover and chapters into a finished file. */
  embedMetadata: boolean;
  /** The most all downloads together may take, in KB/s. Zero is no limit. */
  speedLimitKb: number;
  /** Run the queue only between these two times, `HH:MM`. */
  scheduleEnabled: boolean;
  scheduleStart: string;
  scheduleEnd: string;

  // Appearance
  theme: ThemePreference;
  language: LanguageCode;
  reduceMotion: boolean;
  showAnimatedBackground: boolean;
  uiStyle?: UiStyle;
  uiStyleBrandAccent?: boolean;
  accentColor?: AccentColor;
  appIcon?: AppIcon;
  appIconBlack?: boolean;
  amoledDark?: boolean;

  // Performance
  lowResourceMode: boolean;
  hardwareAcceleration: boolean;
  cacheLimitMb: number;

  // Advanced
  ffmpegPath: string | null;
  enginePath: string | null;
  networkTimeoutSec: number;
  proxyUrl: string | null;
  customUserAgent: string | null;
  debugLogging: boolean;

  // Connection. Desktop only: the phone has no browser to link to, and the
  // Connection section is hidden there rather than showing a dead toggle.
  browserLinkEnabled: boolean;

  // Hotkeys, stored as accelerator strings ("Ctrl+Shift+D").
  hotkeys: Record<HotkeyAction, string>;

  /** Set once the welcome screen has been dismissed. */
  onboardingComplete: boolean;
  /** Interactive setup version seen by this install; 0 prompts upgrades once. */
  onboardingVersion?: number;
}

/** Keep in sync with `CURRENT_ONBOARDING_VERSION` in `src-tauri/src/settings.rs`. */
export const ONBOARDING_VERSION = 2;

export type HotkeyAction =
  | 'pasteUrl'
  | 'download'
  | 'openDownloads'
  | 'openHistory'
  | 'openSettings';

export type ToolKind = 'engine' | 'ffmpeg' | 'jsRuntime';

/** State of the external tools the app shells out to. */
export interface ToolStatus {
  name: ToolKind;
  available: boolean;
  path: string | null;
  version: string | null;
  source: 'bundled' | 'managed' | 'system' | 'custom' | 'missing';
}

export interface ToolsState {
  engine: ToolStatus;
  ffmpeg: ToolStatus;
  /**
   * Desktop only. Android carries its own JavaScript engine inside the APK, so
   * there is nothing to install there and the field arrives unavailable.
   */
  jsRuntime: ToolStatus;
}

export interface ToolInstallProgress {
  tool: ToolKind;
  receivedBytes: number;
  totalBytes: number | null;
  stage: 'downloading' | 'extracting' | 'verifying' | 'done';
}

/** What asking for a newer release of a tool found. Asking downloads nothing. */
export interface ToolUpdateCheck {
  tool: ToolKind;
  installed: string | null;
  /** The newest release's version; for FFmpeg, the day its build went up. */
  latest: string | null;
  /** True only when the backend knows it. Anything it cannot compare is false. */
  upToDate: boolean;
}

/** A newer build of the phone app, found on the release page. */
export interface AppUpdate {
  commit: string;
  assetUrl: string;
  assetSize: number;
  digest: string | null;
  publishedAt: string | null;
}

export interface UpdateProgress {
  receivedBytes: number;
  totalBytes: number | null;
}

export interface CacheStats {
  thumbnailCount: number;
  thumbnailBytes: number;
  metadataCount: number;
  totalBytes: number;
}

export interface DiagnosticsSnapshot {
  appVersion: string;
  os: string;
  engine: ToolStatus;
  ffmpeg: ToolStatus;
  downloadDir: string;
  dbPath: string;
  logPath: string;
  activeDownloads: number;
  queuedDownloads: number;
}

/**
 * How old the session the browser lent us is. `stale` is not an error: the
 * session is still stored, it is simply too old to be trusted, and saying so
 * separately is what lets the interface explain a quiet connection instead of
 * failing at the next members-only link with nothing to show for it.
 */
export type BridgeSessionState = 'none' | 'fresh' | 'stale';

/** A site whose browser session the app can keep. */
export type BridgeSite = 'youtube' | 'tiktok' | 'reddit' | 'x' | 'threads' | 'other';

export type TransferPhase = 'waiting' | 'sending' | 'sent' | 'expired' | 'cancelled' | 'failed';

/** `qr` is an SVG data URI, for an `<img>`. */
export type TransferStart =
  | {
      outcome: 'ready';
      qr: string;
      addresses: string[];
      port: number;
      /** Seconds since the epoch, by this computer's clock. */
      expiresAt: number;
      sites: BridgeSite[];
    }
  | { outcome: 'noNetwork' }
  | { outcome: 'nothingToSend' };

export type TransferRefusal =
  | 'invalid'
  | 'expired'
  | 'used'
  | 'unreachable'
  | 'rejected'
  | 'tampered'
  | 'empty';

export type TransferReceipt =
  | { outcome: 'received'; sites: BridgeSite[] }
  | { outcome: 'refused'; reason: TransferRefusal };

/**
 * Everything the app knows about the browser link without decrypting anything.
 * Nothing here describes a cookie -- see the header of `bridge/protocol.rs`.
 */
/** Where the app keeps the unpacked extension, and the version in it. */
export interface ExtensionFolder {
  path: string;
  version: string | null;
  /** The signed Firefox add-on beside the folder, when this build carries one. */
  firefoxPath: string | null;
}

export interface BridgeStatus {
  supported: boolean;
  /** Whether there is a published extension to send the user to. */
  storeListed: boolean;
  enabled: boolean;
  /** False when the browsers on this machine can no longer start our helper. */
  registered: boolean;
  connected: boolean;
  browser: string | null;
  profileLabel: string | null;
  accountHint: string | null;
  extensionVersion: string | null;
  /** Seconds since the epoch, not milliseconds: it comes from the host. */
  lastPushAt: number | null;
  /** YouTube's session; the account hint above is YouTube's too. */
  session: BridgeSessionState;
  /** TikTok's, lent by the extension's own switch for it. */
  tiktokSession: BridgeSessionState;
  redditSession: BridgeSessionState;
  xSession: BridgeSessionState;
  threadsSession: BridgeSessionState;
  /** Seconds since the epoch, as `lastPushAt`. */
  tiktokLastPushAt: number | null;
  /**
   * The one other site the extension's İndir last lent a sign-in for: fresh
   * for an hour after the press, then none. Never stale.
   */
  otherSession: BridgeSessionState;
  /** Which site that is (`instagram.com`), while it is fresh. */
  otherDomain: string | null;
  hostPath: string | null;
  appVersion: string;
  extensionId: string;
}

export interface LicenseEntry {
  name: string;
  version: string;
  license: string;
  kind: 'npm' | 'cargo' | 'font' | 'asset' | 'external-tool';
  url: string;
  note?: string;
}
