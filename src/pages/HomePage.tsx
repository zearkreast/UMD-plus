import { AnimatePresence, motion } from 'motion/react';
import { readText } from '@tauri-apps/plugin-clipboard-manager';
import { Bell, CircleCheck, Clock, Link2, ListVideo, RotateCcw, type LucideIcon } from 'lucide-react';
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';

import { AnalyzingCard } from '@/components/home/AnalyzingCard';
import { BatchLinks } from '@/components/home/BatchLinks';
import { ClipboardSuggestion } from '@/components/home/ClipboardSuggestion';
import { DownloadOptionsPanel } from '@/components/home/DownloadOptionsPanel';
import { ErrorCard } from '@/components/home/ErrorCard';
import { FollowDialog } from '@/components/home/FollowDialog';
import { GalleryPicker } from '@/components/home/GalleryPicker';
import { Hero } from '@/components/home/Hero';
import { MediaPreviewCard } from '@/components/home/MediaPreviewCard';
import { PlatformIndicator } from '@/components/home/PlatformIndicator';
import { SongMatch } from '@/components/home/SongMatch';
import { TrackList } from '@/components/home/TrackList';
import { UrlInput, type UrlInputHandle } from '@/components/home/UrlInput';
import { useToolInstall } from '@/components/home/useToolInstall';
import { RecentDownloads } from '@/components/history/RecentDownloads';
import { InstallProgress } from '@/components/settings/ToolCard';
import { Button } from '@/components/ui/Button';
import { InlineNotice } from '@/components/ui/InlineNotice';
import { useDebouncedValue } from '@/hooks/useDebouncedValue';
import { errorCopy, useTranslation } from '@/i18n';
import { cn } from '@/lib/cn';
import {
  galleryDownloadLabel,
  pickableItems,
  pickedOf,
  pickedPositions,
} from '@/lib/gallerySelection';
import { formatDay } from '@/lib/format';
import { COLLAPSE, FADE, RISE, T, rise } from '@/lib/motion';
import { IS_MOBILE } from '@/lib/platform';
import { extractUrls, linkIn, normalizeUrl } from '@/lib/url';
import type { SettingsSection } from '@/pages/SettingsPage';
import * as ipc from '@/services/ipc';
import { useAnalysisStore } from '@/stores/useAnalysisStore';
import { useToolsStore } from '@/stores/useToolsStore';
import type { AppErrorInfo, DownloadRequest, KnownLink, Settings } from '@/types';

/** The result arrives as one object: the preview and its options together. */
const READY = rise(10);

/**
 * Something a shortcut asked of Home from wherever the user was. `id` tells
 * one request from the next, so the same kind asked twice is done twice.
 *
 *   focus    put the caret in the address field
 *   paste    take the link on the clipboard and analyse it
 *   primary  Home's next step: Download when a result is ready, Analyze when
 *            a link is waiting in the field, and the field otherwise
 */
export interface HomeRequest {
  kind: 'focus' | 'paste' | 'primary';
  id: number;
}

/**
 * The last request carried out. Kept outside the screen, which is unmounted
 * whenever another is open, so coming back to Home does not do again what was
 * already done before it left.
 */
let lastRequest = 0;

/** Every finished download is something Home can open. */
const anyDownload = () => true;

const openRecent = (path: string) =>
  ipc.openFile(path).then(
    () => true,
    () => null,
  );

interface HomePageProps {
  settings: Settings;
  /** The latest request a shortcut made of Home; see `HomeRequest`. */
  request?: HomeRequest | null;
  onGoToDownloads: () => void;
  /** The followed lists, after following one. */
  onOpenSubscriptions: () => void;
  /** Settings, opened at `section` when there is one to point at. */
  onOpenSettings: (section?: SettingsSection) => void;
  inputRef: React.RefObject<UrlInputHandle | null>;
}

export function HomePage({
  settings,
  request,
  onGoToDownloads,
  onOpenSubscriptions,
  onOpenSettings,
  inputRef,
}: HomePageProps) {
  const { t, language } = useTranslation();

  const url = useAnalysisStore((state) => state.url);
  const analyzedUrl = useAnalysisStore((state) => state.analyzedUrl);
  const phase = useAnalysisStore((state) => state.phase);
  const platform = useAnalysisStore((state) => state.platform);
  const metadata = useAnalysisStore((state) => state.metadata);
  const handoff = useAnalysisStore((state) => state.handoff);
  const error = useAnalysisStore((state) => state.error);
  const options = useAnalysisStore((state) => state.options);
  const clipboardSuggestion = useAnalysisStore((state) => state.clipboardSuggestion);
  const setClipboardSuggestion = useAnalysisStore((state) => state.setClipboardSuggestion);
  const setUrl = useAnalysisStore((state) => state.setUrl);
  const setPlatform = useAnalysisStore((state) => state.setPlatform);
  const setOptions = useAnalysisStore((state) => state.setOptions);
  const analyze = useAnalysisStore((state) => state.analyze);
  const reset = useAnalysisStore((state) => state.reset);
  const replaceMetadata = useAnalysisStore((state) => state.replaceMetadata);

  const tools = useToolsStore((state) => state.tools);
  const checkingTools = useToolsStore((state) => state.checking);
  const engineInstall = useToolsStore((state) => state.installing.engine);
  const { install: installEngine, error: engineInstallError } = useToolInstall('engine');

  const [submitting, setSubmitting] = useState(false);
  // The list on screen being followed: its dialog is open.
  const [following, setFollowing] = useState(false);
  const downloadButtonRef = useRef<HTMLButtonElement | null>(null);
  const [dragging, setDragging] = useState(false);
  // Why the last press of Download did not queue anything.
  const [enqueueError, setEnqueueError] = useState<string | null>(null);
  useEffect(() => setEnqueueError(null), [metadata]);

  // What will be downloaded of an album's songs or a post's items: all of
  // them until the list says otherwise.
  const tracks = metadata?.tracks ?? [];
  const items = metadata?.items ?? [];
  const [picked, setPicked] = useState<Set<number>>(new Set());
  useEffect(() => {
    const listed = metadata?.tracks.length ? metadata.tracks : (metadata?.items ?? []);
    setPicked(new Set(listed.map((entry) => entry.position)));
  }, [metadata]);

  // What the app already has of this. Not a wall: downloading again is a
  // reasonable thing to want, so it only says so, and leaves a list's copies
  // unticked rather than out of reach.
  const [known, setKnown] = useState<KnownLink[]>([]);
  useEffect(() => {
    setKnown([]);
    if (!metadata) return;
    const urls = metadata.listing
      ? metadata.tracks.flatMap((track) => track.url ?? [])
      : [...new Set([metadata.canonicalUrl, metadata.url])];
    let active = true;
    ipc
      .findDownloaded(urls)
      .then((found) => {
        if (!active) return;
        setKnown(found);
        if (metadata.listing) {
          const had = new Set(found.map((link) => link.url));
          setPicked((current) => {
            const next = new Set(current);
            for (const track of metadata.tracks) {
              if (track.url && had.has(track.url)) next.delete(track.position);
            }
            return next;
          });
        }
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [metadata]);
  const alreadyHave = metadata?.listing ? undefined : known[0];
  const isGallery = tracks.length === 0 && items.length > 1;
  // What this mode can take from it -- see `pickableItems`.
  const pickable = pickableItems(items, options.mode);
  const pickingItems = isGallery && pickable.length > 1;
  const pickedCount = pickedOf(pickable, picked).length;

  const engineReady = tools?.engine.available ?? false;
  const engineMissing = !engineReady && tools != null && !checkingTools;
  /** The first discovery pass has not answered yet, either way. */
  const engineUnknown = tools == null || checkingTools;
  /** A link submitted before that answer came, waiting for it. */
  const [heldTarget, setHeldTarget] = useState<string | null>(null);

  // Platform detection is a pure function in Rust; debouncing keeps it off the
  // keystroke path without duplicating the host patterns in TypeScript.
  const debouncedUrl = useDebouncedValue(url, 140);
  useEffect(() => {
    let active = true;
    if (!debouncedUrl.trim()) {
      setPlatform('unknown');
      return;
    }
    ipc.detectPlatform(debouncedUrl).then((detected) => {
      if (active) setPlatform(detected);
    });
    return () => {
      active = false;
    };
  }, [debouncedUrl, setPlatform]);

  const startAnalysis = useCallback(
    (target: string) => {
      // Discovery runs a subprocess per tool and takes about a second, and
      // refusing a link during it threw away the paste that prompted it. The
      // link is kept instead, and analysed the moment the engine reports in.
      if (engineUnknown) {
        setHeldTarget(target);
        return;
      }
      setHeldTarget(null);
      // A missing engine is left to the analysis to report: that is the path
      // that puts Install on screen, and that retries itself below once the
      // engine is there.
      void analyze(target, {
        mode: settings.defaultMode,
        quality: settings.defaultQuality,
        container: settings.defaultContainer,
        outputDir: null,
      });
    },
    [analyze, engineUnknown, settings.defaultContainer, settings.defaultMode, settings.defaultQuality],
  );

  // An analysis that failed only because the engine was missing is retried the
  // moment the engine appears, wherever it was installed from. Otherwise the
  // error card would keep saying "missing" about a tool that is now there.
  const wasEngineReady = useRef(engineReady);
  useEffect(() => {
    const appeared = engineReady && !wasEngineReady.current;
    wasEngineReady.current = engineReady;
    if (!appeared) return;

    // Whatever was submitted while discovery was still running goes first.
    if (heldTarget) {
      startAnalysis(heldTarget);
      return;
    }

    const current = useAnalysisStore.getState();
    if (current.phase === 'error' && current.error?.code === 'engineMissing' && current.url.trim()) {
      startAnalysis(current.url);
    }
  }, [engineReady, heldTarget, startAnalysis]);

  // A pass that ends with no engine hands the link to the card that offers to
  // install one, rather than holding it for something that is not coming.
  useEffect(() => {
    if (engineMissing && heldTarget) startAnalysis(heldTarget);
  }, [engineMissing, heldTarget, startAnalysis]);

  const clearAll = () => reset();

  // Several links pasted or dropped together, waiting to be queued as they
  // are; see `BatchLinks`.
  const [batch, setBatch] = useState<string[] | null>(null);

  /** Take what a paste or a drop brought. Says whether there was a link in it. */
  const take = useCallback(
    (text: string) => {
      const links = extractUrls(text);
      if (links.length > 1) {
        reset();
        setBatch(links);
        return true;
      }
      const link = linkIn(text);
      if (!link) return false;
      setBatch(null);
      setUrl(link);
      startAnalysis(link);
      return true;
    },
    [reset, setUrl, startAnalysis],
  );

  // A paste into the field itself: one line of several links would arrive
  // there run together, so that paste is taken here instead.
  useEffect(() => {
    const onPaste = (event: ClipboardEvent) => {
      const text = event.clipboardData?.getData('text/plain') ?? '';
      if (extractUrls(text).length < 2) return;
      event.preventDefault();
      take(text);
    };
    window.addEventListener('paste', onPaste);
    return () => window.removeEventListener('paste', onPaste);
  }, [take]);

  /** Resolves to whether the clipboard held a link to take. */
  const pasteFromClipboard = useCallback(async () => {
    try {
      const text = await readText();
      return text ? take(text) : false;
    } catch {
      // Clipboard can be unavailable; the field is still usable by typing.
      return false;
    }
  }, [take]);

  // Drag and drop of a link or a text fragment containing one.
  const dropDepth = useRef(0);
  useEffect(() => {
    const onDragEnter = (event: DragEvent) => {
      event.preventDefault();
      dropDepth.current += 1;
      setDragging(true);
    };
    const onDragLeave = (event: DragEvent) => {
      event.preventDefault();
      dropDepth.current -= 1;
      if (dropDepth.current <= 0) {
        dropDepth.current = 0;
        setDragging(false);
      }
    };
    const onDragOver = (event: DragEvent) => event.preventDefault();
    const onDrop = (event: DragEvent) => {
      event.preventDefault();
      dropDepth.current = 0;
      setDragging(false);

      const text =
        event.dataTransfer?.getData('text/uri-list') || event.dataTransfer?.getData('text/plain');
      if (text) take(text);
    };

    window.addEventListener('dragenter', onDragEnter);
    window.addEventListener('dragleave', onDragLeave);
    window.addEventListener('dragover', onDragOver);
    window.addEventListener('drop', onDrop);
    return () => {
      window.removeEventListener('dragenter', onDragEnter);
      window.removeEventListener('dragleave', onDragLeave);
      window.removeEventListener('dragover', onDragOver);
      window.removeEventListener('drop', onDrop);
    };
  }, [take]);

  const buildRequest = (): DownloadRequest | null => {
    if (!metadata) return null;
    return {
      url: metadata.canonicalUrl || metadata.url,
      mode: options.mode,
      quality: options.quality,
      videoFormatId: options.advanced ? options.videoFormatId : null,
      audioFormatId: options.advanced ? options.audioFormatId : null,
      container: options.container,
      watermark: options.watermark,
      outputDir: options.outputDir,
      title: metadata.title,
      thumbnailUrl: metadata.thumbnailUrl,
      platform: metadata.platform,
      audioLanguage: options.audioLanguage,
      subtitleLanguage: options.subtitleLanguage,
      embedSubtitles: (options.subtitleLanguage != null || options.externalSubtitle != null) && options.embedSubtitles && !options.subtitlesOnly,
      subtitlesOnly:
        options.mode === 'video' && (options.subtitleLanguage != null || options.externalSubtitle != null) && options.subtitlesOnly,
      externalSubtitle: options.mode === 'video' ? (options.externalSubtitle?.subtitle ?? null) : null,
      splitChapters: (metadata.chapterCount ?? 0) > 1 && options.mode !== 'image' && options.splitChapters,
      // A link from the browser extension is fetched the way its page fetched
      // it, as its analysis was.
      source: handoff?.source ?? null,
      connections: options.advanced ? options.connections : null,
    };
  };

  // The plain-language pair from the dictionary, keyed by the error code, with
  // the backend's English text as the fallback -- here as a single line.
  const describeError = (info: AppErrorInfo) => {
    const { title, message } = errorCopy(info, IS_MOBILE);
    return `${title}. ${message}`;
  };

  const startDownload = async () => {
    const request = buildRequest();
    if (!request) return;

    setSubmitting(true);
    setEnqueueError(null);
    try {
      // A carousel or album becomes one task per item, so each gets its own
      // progress, retry and history row. Only what is ticked is queued, by
      // position and in the post's order -- all of them named one by one, so
      // a post that changed since it was shown is refused, not guessed at.
      if (tracks.length > 0) await ipc.enqueueGallery(request, [...picked].sort((a, b) => a - b));
      else if (pickingItems) await ipc.enqueueGallery(request, pickedPositions(pickable, picked));
      // One item of a gallery has what this mode asks for: that one.
      else if (isGallery && pickable.length === 1) {
        await ipc.enqueueGallery(request, [pickable[0]!.position]);
      }
      // A single item, or a photo post asked for its sound alone: the post's
      // own formats carry the soundtrack.
      else await ipc.enqueueDownload(request);

      // The download itself is the next thing to look at, and going to the
      // screen that shows it says "added" on its own.
      reset();
      onGoToDownloads();
    } catch (caught) {
      setEnqueueError(describeError(ipc.toAppError(caught)));
    } finally {
      setSubmitting(false);
    }
  };

  const acceptSuggestion = () => {
    if (!clipboardSuggestion) return;
    setUrl(clipboardSuggestion);
    startAnalysis(clipboardSuggestion);
  };

  // The field was edited after the result came in: the card on screen is
  // about another link now, and Download would fetch that one. It stays in
  // view, but nothing is downloaded from it until the new text is analysed.
  // Both sides normalised: a link handed over by the extension or shared in
  // from another app is analysed as it came, and only reads the same as the
  // field once both are put in one form.
  const stale =
    phase === 'ready' && url !== analyzedUrl && normalizeUrl(url) !== normalizeUrl(analyzedUrl);

  // A shortcut's request, carried out once Home is on screen (see App).
  const latest = useRef({ phase, stale, url, startAnalysis, pasteFromClipboard });
  latest.current = { phase, stale, url, startAnalysis, pasteFromClipboard };
  useEffect(() => {
    if (!request || request.id <= lastRequest) return;
    lastRequest = request.id;
    const now = latest.current;
    const focusField = () => inputRef.current?.focus();

    if (request.kind === 'paste') {
      void now.pasteFromClipboard().then((took) => {
        if (!took) focusField();
      });
      return;
    }
    if (request.kind === 'primary') {
      const button = downloadButtonRef.current;
      if (now.phase === 'ready' && !now.stale && button && !button.disabled) {
        button.click();
        return;
      }
      const typed = normalizeUrl(now.url);
      if (typed && now.phase !== 'analyzing' && (now.phase !== 'ready' || now.stale)) {
        now.startAnalysis(typed);
        return;
      }
    }
    focusField();
  }, [request, inputRef]);

  // What the user can do about a failure, beyond trying again. A TikTok post
  // behind a sign-in is answered by the browser's session, and the place that
  // says whether one is lent is Connection -- on the desktop, the only build a
  // browser can lend one to. Once a lent session was tried and still refused,
  // there is nothing left to point at.
  const errorAction =
    error?.code === 'engineMissing'
      ? { label: t('setup.installNow'), onClick: () => void installEngine() }
      : error?.code === 'networkBlocked' && IS_MOBILE
        ? { label: t('error.networkBlocked.action'), onClick: () => void ipc.platformOpenAppSettings() }
        : error?.code === 'tiktokSignIn' && !IS_MOBILE
          ? { label: t('error.tiktokSignIn.action'), onClick: () => onOpenSettings('connection') }
          : error?.code === 'threadsSignIn'
            ? { label: t('error.threadsSignIn.action'), onClick: () => onOpenSettings('connection') }
            : undefined;

  const isCollapsed = phase !== 'idle';
  // Offered only while there is nothing else to do with the field, and only
  // when accepting it could actually start an analysis.
  const suggestion =
    phase === 'idle' && !url.trim() && engineReady ? clipboardSuggestion : null;

  return (
    <div
      className={cn(
        'relative mx-auto flex w-full max-w-[620px] flex-1 flex-col px-6 py-10',
        // Idle, the input is the only thing to do, so it sits in the middle of
        // the window. Once a result exists the content grows downward from the
        // top instead of pushing the input around.
        isCollapsed ? 'justify-start' : 'justify-center',
      )}
    >
      <motion.div
        // Coming back to a result that is already on screen is not a collapse.
        initial={false}
        animate={{
          height: isCollapsed ? 0 : 'auto',
          opacity: isCollapsed ? 0 : 1,
          marginBottom: isCollapsed ? 0 : 32,
        }}
        transition={T.spatial}
        className="shrink-0 overflow-hidden"
      >
        <Hero />
      </motion.div>

      <div data-tour="link" className={cn('shrink-0', isCollapsed && 'pt-6')}>
        <UrlInput
          ref={inputRef}
          value={url}
          onChange={(value) => {
            setBatch(null);
            setUrl(value);
          }}
          onSubmit={startAnalysis}
          onClear={clearAll}
          onPaste={() => void pasteFromClipboard()}
          // A held link is already on its way as far as the user is concerned,
          // so the field says so rather than sitting there looking ignored.
          analyzing={phase === 'analyzing' || heldTarget !== null}
        />
      </div>

      {/* One slot, one height: the suggestion takes the platform row's place
          rather than pushing it down, so a link turning up on the clipboard
          does not move the page under the pointer. */}
      <div className="mt-3">
        <AnimatePresence mode="wait" initial={false}>
          <motion.div
            key={suggestion ? 'suggestion' : 'platform'}
            variants={FADE}
            initial="initial"
            animate="animate"
            exit="exit"
          >
            {suggestion ? (
              <ClipboardSuggestion
                url={suggestion}
                onAccept={acceptSuggestion}
                onDismiss={() => setClipboardSuggestion(null)}
              />
            ) : (
              <PlatformIndicator platform={platform} />
            )}
          </motion.div>
        </AnimatePresence>
      </div>

      {batch && phase === 'idle' && (
        <motion.div variants={RISE} initial="initial" animate="animate" className="mt-4">
          <BatchLinks
            links={batch}
            settings={settings}
            onChange={setBatch}
            onQueued={() => {
              setBatch(null);
              onGoToDownloads();
            }}
          />
        </motion.div>
      )}

      {/* With nothing in the field, what was downloaded last is the likeliest
          thing to be wanted next. */}
      {!IS_MOBILE && !batch && phase === 'idle' && !url.trim() && !engineMissing && (
        <RecentDownloads
          accepts={anyDownload}
          onPress={openRecent}
          rowLabel="downloads.openFileNamed"
          shown={3}
          className="mt-8"
        />
      )}

      {IS_MOBILE && !batch && phase === 'idle' && engineReady && !url.trim() && (
        <p className="mt-4 text-center text-[12.5px] leading-relaxed text-fg-faint">
          {t('input.shareHint')}
        </p>
      )}

      {engineMissing && (
        <motion.div
          variants={RISE}
          initial="initial"
          animate="animate"
          className="mt-4 rounded-[var(--radius-card)] surface-card p-4"
        >
          <h3 className="text-[14px] font-semibold text-fg">{t('setup.title')}</h3>
          <p className="mt-1.5 text-[13px] leading-relaxed text-fg-muted">
            {t(IS_MOBILE ? 'setup.bodyMobile' : 'setup.body')}
          </p>
          {engineInstall ? (
            <InstallProgress progress={engineInstall} className="mt-3" />
          ) : (
            <div className="mt-3 flex gap-2">
              <Button variant="primary" size="sm" onClick={() => void installEngine()}>
                {t('setup.installNow')}
              </Button>
              {/* Not the handler itself: the click event would arrive as a section. */}
              <Button variant="ghost" size="sm" onClick={() => onOpenSettings()}>
                {t('nav.settings')}
              </Button>
            </div>
          )}
          {engineInstallError && !engineInstall && (
            <InlineNotice tone="error" className="mt-2.5">
              {engineInstallError}
            </InlineNotice>
          )}
        </motion.div>
      )}

      <div className="mt-5 flex flex-col gap-4">
        <AnimatePresence mode="wait">
          {phase === 'analyzing' && <AnalyzingCard key="analyzing" />}

          {phase === 'error' && error && (
            <ErrorCard
              key="error"
              error={error}
              onRetry={() => startAnalysis(url)}
              extraAction={errorAction}
              // The setup card above reports the same failure while it is showing.
              actionError={
                error.code === 'engineMissing' && !engineMissing ? engineInstallError : null
              }
            />
          )}

          {phase === 'ready' && metadata && (
            <motion.div
              key="ready"
              variants={READY}
              initial="initial"
              animate="animate"
              exit="exit"
              className="flex flex-col gap-4"
            >
              <MediaPreviewCard metadata={metadata} />

              {metadata.song && (
                <SongMatch metadata={metadata} song={metadata.song} onChosen={replaceMetadata} />
              )}

              {metadata.listUrl && !metadata.listing && (
                <NoteRow
                  icon={ListVideo}
                  action={
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={() => {
                        const list = metadata.listUrl!;
                        setUrl(list);
                        startAnalysis(list);
                      }}
                    >
                      {t('preview.openList')}
                    </Button>
                  }
                >
                  {t('preview.inList')}
                </NoteRow>
              )}

              {metadata.listing && (
                <NoteRow
                  icon={Bell}
                  action={
                    <Button variant="secondary" size="sm" icon={<Bell size={14} />} onClick={() => setFollowing(true)}>
                      {t('follow.button')}
                    </Button>
                  }
                >
                  {t('follow.note')}
                </NoteRow>
              )}
              {metadata.listing && (
                <FollowDialog
                  open={following}
                  onClose={() => setFollowing(false)}
                  request={following ? buildRequest() : null}
                  title={metadata.title}
                  // What was read of it, which is what following can queue.
                  count={tracks.length}
                  onFollowed={() => {
                    setFollowing(false);
                    onOpenSubscriptions();
                  }}
                />
              )}

              {tracks.length > 0 && (
                <TrackList
                  tracks={tracks}
                  picked={picked}
                  onChange={setPicked}
                  title={metadata.listing ? t('tracks.videos') : undefined}
                  totalCount={metadata.listing ? metadata.entryCount : null}
                  known={known}
                />
              )}

              {alreadyHave && (
                <NoteRow
                  icon={alreadyHave.queued ? Clock : CircleCheck}
                  tone={alreadyHave.queued ? 'accent' : 'success'}
                  action={
                    alreadyHave.filePath &&
                    !alreadyHave.queued && (
                      <Button
                        variant="ghost"
                        size="sm"
                        onClick={() => void ipc.revealFile(alreadyHave.filePath!)}
                      >
                        {t('downloads.showInFolder')}
                      </Button>
                    )
                  }
                >
                  {alreadyHave.queued
                    ? t('preview.alreadyQueued')
                    : t('preview.alreadyDownloaded', {
                        date: formatDay(alreadyHave.downloadedAt ?? 0, language),
                      })}
                </NoteRow>
              )}

              {/* Closes rather than vanishes when a mode leaves nothing to pick
                  from: the negative margin cancels the column's gap, and the
                  padding inside brings it back within the part that closes, so
                  the panel below slides up instead of jumping. */}
              <AnimatePresence initial={false}>
                {pickingItems && (
                  <motion.div
                    key="gallery"
                    variants={COLLAPSE}
                    initial="initial"
                    animate="animate"
                    exit="exit"
                    className="-mt-4 overflow-hidden"
                  >
                    <div className="pt-4">
                      <GalleryPicker items={pickable} picked={picked} onChange={setPicked} />
                    </div>
                  </motion.div>
                )}
              </AnimatePresence>

              {/* A song with no recording found has nothing to download until
                  one is picked above. */}
              {!metadata.song?.notFound && (
                <DownloadOptionsPanel
                  metadata={metadata}
                  options={options}
                  onChange={setOptions}
                  defaultDownloadDir={settings.downloadDir}
                  submitting={submitting}
                  onDownload={() => void startDownload()}
                  downloadRef={downloadButtonRef}
                  stale={stale}
                  downloadError={enqueueError}
                  downloadLabel={
                    tracks.length > 0
                      ? t('action.downloadCount', { n: picked.size })
                      : pickingItems
                        ? galleryDownloadLabel(pickable, picked)
                        : undefined
                  }
                  nothingPicked={
                    tracks.length > 0 ? picked.size === 0 : pickingItems && pickedCount === 0
                  }
                  // The line describes the first item, which says nothing about
                  // a pick from a post whose items need not be alike, and a list
                  // has read none of its own.
                  showPlan={!pickingItems && !metadata.listing}
                />
              )}

              <button
                type="button"
                onClick={clearAll}
                className="pressable mx-auto flex items-center gap-1.5 rounded-md px-2 py-1 text-[12.5px] font-medium text-fg-muted hover:text-fg"
              >
                <RotateCcw size={13} />
                {t('preview.startOver')}
              </button>
            </motion.div>
          )}
        </AnimatePresence>
      </div>

      <AnimatePresence>
        {dragging && (
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0, transition: T.microOut }}
            transition={T.micro}
            className="fixed inset-0 z-[700] flex items-center justify-center bg-scrim p-10 backdrop-blur-sm"
          >
            {/* A frame round the whole window says the drop lands anywhere. */}
            <div
              aria-hidden="true"
              className="pointer-events-none absolute inset-4 rounded-[28px] border-2 border-dashed border-[var(--accent)] opacity-60"
            />
            <motion.div
              initial={{ scale: 0.94, y: 8 }}
              animate={{ scale: 1, y: 0 }}
              transition={T.spatial}
              className="surface-card flex flex-col items-center gap-3 rounded-[var(--radius-panel)] px-10 py-7 text-[14px] font-medium text-fg shadow-floating"
            >
              <span className="brand-fill flex size-12 items-center justify-center rounded-2xl">
                <Link2 size={22} />
              </span>
              {t('input.dropHint')}
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

/**
 * A line about the result rather than part of it -- the list it belongs to,
 * that it was fetched before -- with what to do about it at its end.
 */
function NoteRow({
  icon: Icon,
  tone = 'accent',
  action,
  children,
}: {
  icon: LucideIcon;
  tone?: 'accent' | 'success';
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className="surface-card flex items-center gap-3 rounded-[var(--radius-card)] py-2 pl-2.5 pr-2">
      <span
        aria-hidden="true"
        className={cn(
          'flex size-8 shrink-0 items-center justify-center rounded-[9px]',
          tone === 'success' ? 'bg-success-soft text-success' : 'bg-accent-soft text-accent',
        )}
      >
        <Icon size={15} strokeWidth={2.2} />
      </span>
      <span className="min-w-0 flex-1 text-[13px] leading-snug text-fg-muted">{children}</span>
      {action}
    </div>
  );
}
