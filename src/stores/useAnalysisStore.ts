import { create } from 'zustand';

import { fitContainer, fitQuality } from '@/lib/downloadOptions';
import { titledFromHandoff, type HandoffContext } from '@/lib/handoff';
import { normalizeUrl } from '@/lib/url';
import * as ipc from '@/services/ipc';
import type {
  AppErrorInfo,
  DownloadMode,
  MediaMetadata,
  PlatformId,
  QualityPreference,
  SubtitleHit,
  WatermarkPreference,
} from '@/types';

export type AnalysisPhase = 'idle' | 'analyzing' | 'ready' | 'error';

/** The user's pending choices for the media currently on screen. */
export interface DownloadOptions {
  mode: DownloadMode;
  quality: QualityPreference;
  container: string | null;
  watermark: WatermarkPreference;
  videoFormatId: string | null;
  audioFormatId: string | null;
  outputDir: string | null;
  advanced: boolean;
  /** The sound track's language, where there are several. Null: the original. */
  audioLanguage: string | null;
  /** The subtitles to fetch with it. Null: none. */
  subtitleLanguage: string | null;
  /** Write them into the video rather than beside it. */
  embedSubtitles: boolean;
  /** Fetch the subtitles and not the video. */
  subtitlesOnly: boolean;
  /** Subtitles picked from a subtitle site, in place of the video's own. */
  externalSubtitle: SubtitleHit | null;
  /** Also write each chapter as a file of its own. */
  splitChapters: boolean;
  /** Connections to split a file over. Null: automatic. */
  connections: number | null;
}

interface AnalysisState {
  url: string;
  /**
   * The link the result on screen was read from. The field can be edited
   * after that, and until the new text is analysed the result describes
   * another link: Download would fetch the old one.
   */
  analyzedUrl: string;
  platform: PlatformId;
  phase: AnalysisPhase;
  metadata: MediaMetadata | null;
  error: AppErrorInfo | null;
  options: DownloadOptions;
  /** A link noticed on the clipboard, offered under the empty field on Home
   *  rather than acted on. Not part of an analysis, so `reset` leaves it be. */
  clipboardSuggestion: string | null;
  /**
   * The page and headers of a link the browser extension handed over, kept
   * while that link is the one in the field: Home analyses it and builds its
   * download with them. Typing another address lets them go.
   */
  handoff: HandoffContext | null;

  setUrl: (url: string) => void;
  setClipboardSuggestion: (url: string | null) => void;
  setPlatform: (platform: PlatformId) => void;
  /**
   * `handoff` is given for a link the extension handed over. Analysing the
   * same link again without one -- a retry, the engine turning up -- keeps
   * what it brought; another link drops it.
   */
  analyze: (url: string, defaults: Partial<DownloadOptions>, handoff?: HandoffContext) => Promise<void>;
  cancel: () => void;
  reset: () => void;
  /** The same link read again, as when a song's recording was chosen by hand. */
  replaceMetadata: (metadata: MediaMetadata) => void;
  setOptions: (patch: Partial<DownloadOptions>) => void;
}

const DEFAULT_OPTIONS: DownloadOptions = {
  mode: 'video',
  quality: { type: 'best' },
  container: null,
  watermark: 'any',
  videoFormatId: null,
  audioFormatId: null,
  outputDir: null,
  advanced: false,
  audioLanguage: null,
  subtitleLanguage: null,
  embedSubtitles: false,
  subtitlesOnly: false,
  externalSubtitle: null,
  splitChapters: false,
  connections: null,
};

/**
 * Guards against a slow earlier analysis overwriting a newer one. Each call
 * takes a token; only the most recent token is allowed to commit a result.
 */
let requestToken = 0;

export const useAnalysisStore = create<AnalysisState>((set, get) => ({
  url: '',
  analyzedUrl: '',
  platform: 'unknown',
  phase: 'idle',
  metadata: null,
  error: null,
  options: DEFAULT_OPTIONS,
  clipboardSuggestion: null,
  handoff: null,

  // Anything in the field, typed or put there, answers the suggestion.
  setUrl: (url) =>
    set((state) => ({
      url,
      ...(url ? { clipboardSuggestion: null } : {}),
      handoff: state.handoff && state.handoff.url === url ? state.handoff : null,
    })),

  setClipboardSuggestion: (suggestion) => {
    // The link already in the field is not news. Without this it would be
    // offered again the moment its own download was queued and the field cleared.
    if (suggestion && suggestion === normalizeUrl(get().url)) return;
    set({ clipboardSuggestion: suggestion });
  },
  setPlatform: (platform) => set({ platform }),

  analyze: async (url, defaults, handoff) => {
    const token = ++requestToken;
    const kept = handoff ?? (get().handoff?.url === url ? get().handoff : null);
    set({
      url,
      analyzedUrl: url,
      handoff: kept,
      clipboardSuggestion: null,
      phase: 'analyzing',
      error: null,
      metadata: null,
      options: { ...DEFAULT_OPTIONS, ...defaults },
    });

    try {
      const metadata = titledFromHandoff(await ipc.analyzeUrl(url, kept?.source ?? null), kept);
      if (token !== requestToken) return;

      set((state) => ({
        phase: 'ready',
        metadata,
        platform: metadata.platform,
        options: reconcileOptions(state.options, metadata),
      }));
    } catch (error) {
      if (token !== requestToken) return;
      set({ phase: 'error', error: ipc.toAppError(error) });
    }
  },

  cancel: () => {
    // The Rust side has no cancel for a single analyze call (it is one short
    // subprocess), so the result is dropped by invalidating the token.
    requestToken += 1;
    set({ phase: 'idle', metadata: null, error: null });
  },

  reset: () => {
    requestToken += 1;
    set({
      url: '',
      analyzedUrl: '',
      platform: 'unknown',
      phase: 'idle',
      metadata: null,
      error: null,
      options: DEFAULT_OPTIONS,
      handoff: null,
    });
  },

  replaceMetadata: (metadata) => {
    requestToken += 1;
    set((state) => ({
      phase: 'ready',
      metadata,
      error: null,
      options: reconcileOptions(state.options, metadata),
    }));
  },

  setOptions: (patch) => {
    const next = { ...get().options, ...patch };

    // Switching mode invalidates an explicit stream choice made for the old
    // one, and a quality chosen for it: a height has no meaning for a song.
    if (patch.mode && patch.mode !== get().options.mode) {
      next.videoFormatId = null;
      next.audioFormatId = null;
      next.container = null;
      const metadata = get().metadata;
      if (metadata && !patch.quality) next.quality = fitQuality(next.quality, next.mode, metadata);
    }
    set({ options: next });
  },
}));

/**
 * Fold what the source actually offers into the user's defaults, so the panel
 * never opens on an option this particular media cannot satisfy.
 */
function reconcileOptions(options: DownloadOptions, metadata: MediaMetadata): DownloadOptions {
  // A list offers nothing of its own yet, and sound or picture both fit it.
  // Its defaults are still fitted to the kind of file: a song from a list is
  // no more an MP4 than a single one is.
  if (metadata.listing) {
    const mode = options.mode === 'image' ? 'video' : options.mode;
    return {
      ...options,
      mode,
      container: mode === options.mode ? fitContainer(options.container, mode) : null,
      quality: fitQuality(options.quality, mode, metadata),
    };
  }

  const next = { ...options };

  const hasVideo = metadata.formats.some((format) => format.hasVideo);
  const hasAudio = metadata.formats.some((format) => format.hasAudio);
  const hasImage = metadata.formats.some((format) => format.kind === 'image');

  if (next.mode === 'video' && !hasVideo) {
    // A photo post may come with a soundtrack, but the photos are the post.
    next.mode = hasImage ? 'image' : 'audio';
  } else if (next.mode === 'audio' && !hasAudio) {
    next.mode = hasVideo ? 'video' : 'image';
  } else if (next.mode === 'image' && !hasImage) {
    next.mode = hasVideo ? 'video' : 'audio';
  }

  // A default container belongs to the kind of file it was chosen for: an MP4
  // preference means nothing for a photo, and would otherwise try to "convert"
  // one into video -- and the Settings default is checked as well, since the
  // default type there need not be the kind it was set for.
  next.container = next.mode === options.mode ? fitContainer(next.container, next.mode, metadata) : null;

  // The same for the quality, which also has to be one this medium offers,
  // or the menu opens on a blank.
  next.quality = fitQuality(next.quality, next.mode, metadata);

  // Only offer "without watermark" where a clean rendition genuinely exists.
  if (metadata.watermarkSupport !== 'cleanAvailable') {
    next.watermark = 'any';
  }

  return next;
}
