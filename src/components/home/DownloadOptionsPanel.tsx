import { AnimatePresence, motion } from 'motion/react';
import { open } from '@tauri-apps/plugin-dialog';
import { useEffect, useMemo, useState, type Ref } from 'react';

import {
  ChevronDown,
  Download,
  Folder,
  FolderOpen,
  MEDIA_ICONS,
  Search,
  Sliders,
  TriangleAlert,
} from '@/components/ui/icons';
import { SubtitleSearchDialog } from '@/components/home/SubtitleSearchDialog';
import { useToolInstall } from '@/components/home/useToolInstall';
import { InstallProgress } from '@/components/settings/ToolCard';
import { Button } from '@/components/ui/Button';
import { Dropdown } from '@/components/ui/Dropdown';
import { InlineNotice } from '@/components/ui/InlineNotice';
import { Segmented, type SegmentedOption } from '@/components/ui/Segmented';
import { Toggle } from '@/components/ui/Toggle';
import { Tooltip } from '@/components/ui/Tooltip';
import { errorCopy, useTranslation } from '@/i18n';
import { cn } from '@/lib/cn';
import { COLLAPSE } from '@/lib/motion';
import {
  audioLanguageOptions,
  audioStreamOptions,
  availableModes,
  containerOptions,
  decodeQuality,
  encodeQuality,
  qualityOptions,
  subtitleOptions,
  videoStreamOptions,
  watermarkState,
} from '@/lib/downloadOptions';
import { formatBytes, truncateMiddle } from '@/lib/format';
import { IS_MOBILE } from '@/lib/platform';
import * as ipc from '@/services/ipc';
import type { DownloadOptions } from '@/stores/useAnalysisStore';
import { useSettingsStore } from '@/stores/useSettingsStore';
import { useToolsStore } from '@/stores/useToolsStore';
import type { DownloadMode, DownloadRequest, MediaMetadata, WatermarkPreference } from '@/types';

interface DownloadOptionsPanelProps {
  metadata: MediaMetadata;
  options: DownloadOptions;
  onChange: (patch: Partial<DownloadOptions>) => void;
  defaultDownloadDir: string;
  onDownload: () => void;
  submitting: boolean;
  /** Why the last press of Download did not queue anything. */
  downloadError?: string | null;
  /** The button's words when it downloads a pick from a list; "İndir" otherwise. */
  downloadLabel?: string;
  /** A list with nothing picked: nothing to download. */
  nothingPicked?: boolean;
  /** Whether to say what the button fetches. Off while picking from a gallery:
   *  the line describes the first item, and the items need not be alike. */
  showPlan?: boolean;
  /** The Download button, for the shortcut that presses it. */
  downloadRef?: Ref<HTMLButtonElement>;
  /** The link in the field is no longer the one these options are for. */
  stale?: boolean;
}

/** What a file may be split over: automatic, one connection, or a number. */
const CONNECTION_CHOICES = ['auto', '1', '2', '4', '8', '16'] as const;

export function DownloadOptionsPanel({
  metadata,
  options,
  onChange,
  defaultDownloadDir,
  onDownload,
  submitting,
  downloadError,
  downloadLabel,
  nothingPicked = false,
  showPlan = true,
  downloadRef,
  stale = false,
}: DownloadOptionsPanelProps) {
  const { t } = useTranslation();
  const [plan, setPlan] = useState<ipc.PlanSummary | null>(null);
  const [planError, setPlanError] = useState<string | null>(null);

  // Read live rather than snapshotting into the plan: installing FFmpeg from
  // the warning below has to clear that warning without the user having to
  // touch another control first.
  const subtitleSearchEnabled = useSettingsStore((state) => state.settings?.subtitleSearchEnabled === true);
  const ffmpegAvailable = useToolsStore((state) => state.tools?.ffmpeg.available ?? false);
  const ffmpegInstall = useToolsStore((state) => state.installing.ffmpeg);
  const { install: installFfmpeg, error: ffmpegInstallError } = useToolInstall('ffmpeg');

  const modes = useMemo(() => availableModes(metadata), [metadata]);
  const qualities = useMemo(
    () => qualityOptions(metadata, options.mode),
    [metadata, options.mode],
  );
  const containers = useMemo(
    () => containerOptions(options.mode, ffmpegAvailable, metadata),
    [options.mode, ffmpegAvailable, metadata],
  );
  const watermark = watermarkState(metadata);
  const languages = useMemo(() => audioLanguageOptions(metadata), [metadata]);
  const subtitles = useMemo(() => subtitleOptions(metadata), [metadata]);
  const [findingSubtitles, setFindingSubtitles] = useState(false);
  const subtitlesAlone =
    options.subtitlesOnly && options.mode === 'video' && (options.subtitleLanguage != null || options.externalSubtitle != null);
  const placement = options.subtitlesOnly ? 'only' : options.embedSubtitles ? 'embed' : 'file';
  const placements = [
    { value: 'file' as const, label: t('options.subtitleFile') },
    { value: 'embed' as const, label: t('options.subtitleEmbed') },
    { value: 'only' as const, label: t('options.subtitleOnly') },
  ];

  // The popup's Subtitles button opens a video with no language chosen yet:
  // the first one offered, which the user can still change.
  const firstSubtitle = subtitles[1]?.value ?? null;
  useEffect(() => {
    if (options.subtitlesOnly && !options.subtitleLanguage && !options.externalSubtitle && firstSubtitle) {
      onChange({ subtitleLanguage: firstSubtitle, mode: 'video' });
    }
  }, [options.subtitlesOnly, options.subtitleLanguage, options.externalSubtitle, firstSubtitle, onChange]);

  // Only what the plan depends on: every new request sends the whole metadata
  // across to be planned again, and the folder or subtitles change nothing.
  const request = useMemo<DownloadRequest>(
    () => ({
      url: metadata.canonicalUrl || metadata.url,
      mode: options.mode,
      quality: options.quality,
      videoFormatId: options.advanced ? options.videoFormatId : null,
      audioFormatId: options.advanced ? options.audioFormatId : null,
      container: options.container,
      watermark: options.watermark,
      outputDir: null,
      title: metadata.title,
      thumbnailUrl: metadata.thumbnailUrl,
      platform: metadata.platform,
      audioLanguage: options.audioLanguage,
    }),
    [
      metadata,
      options.mode,
      options.quality,
      options.advanced,
      options.videoFormatId,
      options.audioFormatId,
      options.container,
      options.watermark,
      options.audioLanguage,
    ],
  );

  // Ask the backend what this selection resolves to. Re-runs on every change,
  // but it is a pure in-process call with no I/O.
  useEffect(() => {
    let active = true;
    ipc
      .summarizePlan(metadata, request)
      .then((summary) => {
        if (!active) return;
        setPlan(summary);
        setPlanError(null);
      })
      .catch((error) => {
        if (!active) return;
        setPlan(null);
        // In the user's language, as every other failure on Home is said.
        const { title, message } = errorCopy(ipc.toAppError(error), IS_MOBILE);
        setPlanError(`${title}. ${message}`);
      });
    return () => {
      active = false;
    };
    // Re-planning when FFmpeg appears matters: a merge that was impossible a
    // moment ago becomes possible, and the summary has to say so.
  }, [metadata, request, ffmpegAvailable]);

  const modeOptions: SegmentedOption<DownloadMode>[] = modes.map((mode) => ({
    value: mode,
    label: t(`options.mode${mode[0]!.toUpperCase()}${mode.slice(1)}` as never),
    icon: MEDIA_ICONS[mode],
  }));

  const pickFolder = async () => {
    const selected = await open({
      directory: true,
      multiple: false,
      defaultPath: options.outputDir ?? defaultDownloadDir,
    });
    if (typeof selected === 'string') onChange({ outputDir: selected });
  };

  const ffmpegBlocked = plan?.needsFfmpeg === true && !ffmpegAvailable;
  const outputDir = options.outputDir ?? defaultDownloadDir;

  return (
    <section className="min-w-0 rounded-[var(--radius-card)] surface-card p-4">
      {modeOptions.length > 1 && (
        <Segmented
          value={options.mode}
          options={modeOptions}
          onChange={(mode) => onChange({ mode })}
          label={t('options.mode')}
          className="mb-4"
        />
      )}

      <div className="grid grid-cols-1 gap-3 min-[350px]:grid-cols-2">
        <Dropdown
          label={t('options.quality')}
          value={encodeQuality(options.quality)}
          options={qualities}
          onChange={(key) => onChange({ quality: decodeQuality(key) })}
          disabled={options.advanced}
        />

        <Dropdown
          label={t('options.format')}
          value={options.container ?? ''}
          options={containers}
          onChange={(container) => onChange({ container: container || null })}
        />
      </div>

      {languages.length > 1 && options.mode !== 'image' && (
        <div className="mt-3">
          <Dropdown
            label={t('options.audioLanguage')}
            value={options.audioLanguage ?? ''}
            options={languages}
            onChange={(language) => onChange({ audioLanguage: language || null })}
            disabled={options.advanced}
          />
        </div>
      )}

      {subtitles.length > 1 && options.mode === 'video' && (
        <div className="mt-3 grid min-w-0 grid-cols-1 gap-3">
          <Dropdown
            label={t('options.subtitles')}
            value={options.subtitleLanguage ?? ''}
            options={subtitles}
            onChange={(language) => onChange({ subtitleLanguage: language || null, externalSubtitle: null })}
          />
          {options.subtitleLanguage && (
            <Segmented
              label={t('options.subtitlePlacement')}
              value={placement}
              options={placements}
              onChange={(value) => onChange({ embedSubtitles: value === 'embed', subtitlesOnly: value === 'only' })}
              size="sm"
            />
          )}
        </div>
      )}

      {(subtitleSearchEnabled || options.externalSubtitle != null) &&
        options.mode === 'video' &&
        !metadata.listing &&
        !metadata.song && (
        <div className="mt-3 grid min-w-0 grid-cols-1 gap-3">
          <div className="flex flex-wrap items-center gap-x-3 gap-y-2 rounded-[var(--radius-control)] bg-fill px-3 py-2.5">
            <span className="min-w-0 flex-1 basis-[160px]">
              <span className="block text-[13px] font-medium text-fg">{t('subsearch.row')}</span>
              <span className="block truncate text-[12px] text-fg-muted">
                {options.externalSubtitle
                  ? options.externalSubtitle.release || t('subsearch.unnamed')
                  : t('subsearch.rowHint')}
              </span>
            </span>
            <div className="flex max-w-full flex-wrap items-center gap-2">
              {options.externalSubtitle && (
                <Button variant="ghost" size="sm" onClick={() => onChange({ externalSubtitle: null })}>
                  {t('subsearch.remove')}
                </Button>
              )}
              <Button variant="secondary" size="sm" icon={<Search size={15} />} onClick={() => setFindingSubtitles(true)}>
                {options.externalSubtitle ? t('subsearch.change') : t('subsearch.find')}
              </Button>
            </div>
          </div>
          {options.externalSubtitle && !options.subtitleLanguage && (
            <Segmented
              label={t('options.subtitlePlacement')}
              value={placement}
              options={placements}
              onChange={(value) => onChange({ embedSubtitles: value === 'embed', subtitlesOnly: value === 'only' })}
              size="sm"
            />
          )}
          <SubtitleSearchDialog
            open={findingSubtitles}
            onClose={() => setFindingSubtitles(false)}
            title={metadata.title}
            onPick={(hit) => {
              onChange({ externalSubtitle: hit, subtitleLanguage: null });
              setFindingSubtitles(false);
            }}
          />
        </div>
      )}

      {(metadata.chapterCount ?? 0) > 1 && options.mode !== 'image' && !metadata.listing && (
        <label className="mt-3 flex items-center justify-between gap-3 rounded-[var(--radius-control)] bg-fill px-3 py-2.5">
          <span className="min-w-0">
            <span className="block text-[13px] font-medium text-fg">{t('options.splitChapters')}</span>
            <span className="block text-[12px] text-fg-muted">
              {t('options.splitChaptersHint', { n: metadata.chapterCount ?? 0 })}
            </span>
          </span>
          <Toggle
            checked={options.splitChapters}
            onChange={(checked) => onChange({ splitChapters: checked })}
            label={t('options.splitChapters')}
          />
        </label>
      )}

      {watermark !== 'hidden' && (
        <div className="mt-3">
          {watermark === 'available' ? (
            <Segmented
              label={t('options.watermark')}
              value={options.watermark}
              options={[
                { value: 'any', label: t('options.watermarkAny') },
                { value: 'cleanOnly', label: t('options.watermarkClean') },
              ]}
              onChange={(value) => onChange({ watermark: value as WatermarkPreference })}
              size="sm"
            />
          ) : (
            <InlineNotice>{t('options.watermarkUnavailable')}</InlineNotice>
          )}
        </div>
      )}

      {/* Labelled and filled like the dropdowns above it, so the panel reads as
          one column of fields rather than fields and a box. */}
      <div className="mt-3 flex flex-col gap-1.5">
        <span className="text-[12.5px] font-medium text-fg-muted">{t('options.saveTo')}</span>
        <div
          className={cn(
            'flex items-center gap-2 rounded-[var(--radius-control)] bg-fill pl-3 pr-1',
            IS_MOBILE ? 'h-12' : 'h-9',
          )}
        >
          <Folder size={15} className="shrink-0 text-fg-muted" />
          <Tooltip label={outputDir}>
            <span
              className={cn(
                'min-w-0 flex-1 truncate text-fg',
                IS_MOBILE ? 'text-[15px]' : 'text-[13.5px]',
              )}
            >
              {truncateMiddle(outputDir, 46)}
            </span>
          </Tooltip>
          {/* Android has no folder picker that yields a writable path. */}
          {!IS_MOBILE && (
            <button
              type="button"
              onClick={pickFolder}
              className="pressable inline-flex h-7 shrink-0 items-center gap-1.5 rounded-[7px] px-2 text-[12.5px] font-medium text-accent hover:bg-accent-soft"
            >
              <FolderOpen size={15} />
              {t('options.change')}
            </button>
          )}
        </div>
      </div>

      {/* A list has no streams of its own to pick from. */}
      {!metadata.listing && (
        <button
          type="button"
          onClick={() => onChange({ advanced: !options.advanced })}
          aria-expanded={options.advanced}
          className="pressable -ml-1.5 mt-3 flex items-center gap-1.5 rounded-md px-1.5 py-1 text-[12.5px] font-medium text-fg-muted hover:text-fg"
        >
          <Sliders size={13} />
          {options.advanced ? t('options.advancedHide') : t('options.advanced')}
          <ChevronDown
            size={13}
            className={cn(
              'transition-transform duration-150 ease-out-quint',
              options.advanced && 'rotate-180',
            )}
          />
        </button>
      )}

      <AnimatePresence initial={false}>
        {options.advanced && (
          <motion.div
            variants={COLLAPSE}
            initial="initial"
            animate="animate"
            exit="exit"
            className="overflow-hidden"
          >
            <div className="mt-2 grid gap-3">
              {/* Each menu shows what the plan took until one is picked by
                  hand, and picking one commits the other as it is shown. Left
                  uncommitted, the other went out empty: a sound lent by
                  another rendition came back as that whole rendition, and
                  "None" fell straight back to the plan's sound. */}
              <Dropdown
                label={t('options.videoStream')}
                value={options.videoFormatId ?? plan?.videoFormatId ?? ''}
                options={videoStreamOptions(metadata, options.videoFormatId ?? plan?.videoFormatId)}
                onChange={(id) =>
                  onChange({
                    videoFormatId: id || null,
                    audioFormatId: options.audioFormatId ?? plan?.audioFormatId ?? null,
                  })
                }
                disabled={options.mode === 'audio'}
              />
              <Dropdown
                label={t('options.audioStream')}
                value={options.audioFormatId ?? plan?.audioFormatId ?? ''}
                options={audioStreamOptions(metadata, options.audioFormatId ?? plan?.audioFormatId)}
                onChange={(id) =>
                  onChange({
                    audioFormatId: id || null,
                    videoFormatId: options.videoFormatId ?? plan?.videoFormatId ?? null,
                  })
                }
              />
              <Dropdown
                label={t('options.connections')}
                value={options.connections == null ? 'auto' : String(options.connections)}
                options={CONNECTION_CHOICES.map((choice) => ({
                  value: choice,
                  label:
                    choice === 'auto'
                      ? t('options.connectionsAuto')
                      : choice === '1'
                        ? t('options.connectionsOff')
                        : t('options.connectionsCount', { n: Number(choice) }),
                }))}
                onChange={(choice) => onChange({ connections: choice === 'auto' ? null : Number(choice) })}
              />
              <p className="-mt-1.5 px-0.5 text-[12px] leading-snug text-fg-muted">
                {t(options.connections == null ? 'options.connectionsAutoHint' : 'options.connectionsFixedHint')}
              </p>
            </div>
          </motion.div>
        )}
      </AnimatePresence>

      {ffmpegBlocked && (
        <div className="mt-3.5 flex items-start gap-2.5 rounded-[var(--radius-control)] bg-warning-soft p-3">
          <TriangleAlert size={15} className="mt-px shrink-0 text-warning" />
          <div className="min-w-0 flex-1">
            <p className="text-[12.5px] leading-relaxed text-warning">
              {t('error.ffmpegMissing.message')}
            </p>
            {ffmpegInstall ? (
              <InstallProgress progress={ffmpegInstall} className="mt-2" />
            ) : (
              <Button size="sm" className="mt-2" onClick={() => void installFfmpeg()}>
                {t('setup.installNow')}
              </Button>
            )}
            {ffmpegInstallError && !ffmpegInstall && (
              <InlineNotice tone="error" className="mt-2">
                {ffmpegInstallError}
              </InlineNotice>
            )}
          </div>
        </div>
      )}

      {planError && (
        <InlineNotice tone="error" className="mt-3.5">
          {planError}
        </InlineNotice>
      )}

      {stale && (
        <InlineNotice className="mt-3.5">{t('preview.stale')}</InlineNotice>
      )}

      <Button
        ref={downloadRef}
        variant="cta"
        size="lg"
        fullWidth
        icon={<Download size={18} />}
        loading={submitting}
        disabled={ffmpegBlocked || plan == null || nothingPicked || stale}
        onClick={onDownload}
        className="mt-4"
      >
        {submitting ? t('action.preparing') : (downloadLabel ?? t('action.download'))}
      </Button>

      {downloadError && (
        <InlineNotice tone="error" className="mt-2.5">
          {downloadError}
        </InlineNotice>
      )}

      {/* What the button will fetch, as one plain line: the resolved format,
          and roughly how big it is when the source said. */}
      {plan && showPlan && (
        <p className="mt-2.5 flex flex-wrap items-center justify-center gap-x-3 text-[12.5px] text-fg-muted">
          {subtitlesAlone ? (
            <span>{t('options.subtitleOnly')}</span>
          ) : (
            <>
              <span>{plan.label}</span>
              {plan.estimatedBytes != null && (
                <span className="tabular">~{formatBytes(plan.estimatedBytes)}</span>
              )}
            </>
          )}
        </p>
      )}
    </section>
  );
}
