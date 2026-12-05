import { AnimatePresence, motion } from 'motion/react';
import {
  Activity,
  ArrowUpToLine,
  FolderOpen,
  ListMusic,
  Pause,
  Play,
  RotateCw,
  Share,
  WifiOff,
  X,
} from 'lucide-react';
import { memo, useEffect, useState } from 'react';

import { SongPicker } from '@/components/songs/SongPicker';
import { IconButton } from '@/components/ui/IconButton';
import { ROW_LINE } from '@/components/ui/ListGroup';
import { PlatformBadge } from '@/components/ui/PlatformBadge';
import { Progress } from '@/components/ui/Progress';
import { SourceLink } from '@/components/ui/SourceLink';
import { useFileActions } from '@/hooks/useFileActions';
import { useThumbnail } from '@/hooks/useThumbnail';
import { errorCopy, errorMessage, useTranslation } from '@/i18n';
import type { TranslationKey } from '@/i18n';
import { cn } from '@/lib/cn';
import { PROBLEM_TEXT } from '@/lib/fileProblem';
import { clampPercent, formatBytes, formatEta, formatSpeed } from '@/lib/format';
import { COLLAPSE, LIST_ITEM } from '@/lib/motion';
import { IS_MOBILE } from '@/lib/platform';
import { qualityText } from '@/lib/qualityLabel';
import * as ipc from '@/services/ipc';
import type { DownloadStage, DownloadTask, SongCandidate, SongInfo } from '@/types';

interface DownloadCardProps {
  task: DownloadTask;
  onPause: (id: string) => void;
  onResume: (id: string) => void;
  onCancel: (id: string) => void;
  onRetry: (id: string) => void;
  onRemove: (id: string) => void;
  /** Move a waiting download to the front of the queue. */
  onNext?: (id: string) => void;
  /** Open the download's detail window. A row still to finish opens it when pressed. */
  onDetails?: (id: string) => void;
}

/** Stages that are simply "downloading"; the bar already says that. */
const TRANSFER_STAGES: ReadonlySet<DownloadStage> = new Set(['video', 'audio', 'image']);

/** 30px under a pointer, 36px under a fingertip. */
const ACTION_SIZE = IS_MOBILE ? 'sm' : 'md';

const LINE = cn(ROW_LINE, 'gap-x-3');

/**
 * What a download says while the line is down: that it is waiting, and how
 * long until it tries again. The backend sends the moment once, so the
 * seconds are counted here.
 */
function WaitingForNetwork({ until, wifi }: { until: number; wifi: boolean }) {
  const { t } = useTranslation();
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, []);
  const seconds = Math.max(0, Math.ceil((until - now) / 1000));

  return (
    <>
      <span className="flex min-w-0 items-center gap-1.5 text-warning">
        <WifiOff size={13} className="shrink-0" />
        <span className="truncate">
          {t(wifi ? 'downloads.waitingForWifi' : 'downloads.waitingForNetwork')}
        </span>
      </span>
      {seconds > 0 && <span>{t('downloads.retryIn', { n: seconds })}</span>}
    </>
  );
}

/**
 * One row of the downloads list: thumbnail, title, a single line saying what
 * state it is in, and the actions that state allows.
 *
 * Memoised on the task object: progress events replace only the affected task,
 * so an active download re-renders its own row and leaves the rest alone.
 */
export const DownloadCard = memo(function DownloadCard({
  task,
  onPause,
  onResume,
  onCancel,
  onRetry,
  onRemove,
  onNext,
  onDetails,
}: DownloadCardProps) {
  const { t } = useTranslation();
  const { src } = useThumbnail(task.thumbnailUrl);
  const [showError, setShowError] = useState(false);

  const { progress, status } = task;
  const percent = clampPercent(progress.percent);
  const isActive = status === 'downloading' || status === 'preparing' || status === 'processing';
  const isDone = status === 'completed';
  const isAbandoned = status === 'failed' || status === 'canceled';
  const waitingUntil = isActive ? (progress.waitingForNetwork ?? null) : null;
  const outputPath = isDone ? task.outputPath : null;
  // A finished row is a button that opens its file, which is a big target to
  // press for nothing when the file has since been moved or deleted. The
  // attempt is what finds that out, so the row says what it found: gone only
  // when the backend said so, and otherwise which press did not work.
  const file = useFileActions(outputPath);
  // A row still to finish opens its detail window, as a finished one opens
  // its file.
  const details = onDetails && !isDone && !isAbandoned ? () => onDetails(task.id) : null;

  // A song from Spotify that came out wrong, or not at all, can have its
  // recording picked by hand and be downloaded again with it.
  const pickable = task.platform === 'spotify' && (isDone || status === 'failed');
  const [picking, setPicking] = useState(false);
  const [song, setSong] = useState<SongInfo | null>(null);
  const [songError, setSongError] = useState<string | null>(null);
  const openPicker = () => {
    setPicking(true);
    setSong(null);
    setSongError(null);
    ipc
      .songChoices(task.request.url, task.request.entry ?? null)
      .then(setSong)
      .catch((error) => setSongError(errorMessage(ipc.toAppError(error), IS_MOBILE)));
  };
  const chooseSong = async (choice: string, candidate: SongCandidate | null) => {
    await ipc.chooseSong({
      url: task.request.url,
      entry: task.request.entry ?? null,
      choice,
      candidate,
      turnedDown: song?.matched?.url ?? null,
      taskId: task.id,
    });
    setPicking(false);
  };

  const copy = task.error ? errorCopy(task.error, IS_MOBILE) : null;
  const errorTitle = copy?.title ?? t('downloads.failed');
  const technical = status === 'failed' ? task.error?.technical : null;

  const main = (
    <>
      <div
        className={cn(
          'flex h-11 w-[72px] shrink-0 items-center justify-center overflow-hidden',
          'rounded-[var(--radius-thumb)] bg-surface-sunken ring-1 ring-inset ring-[var(--border)]',
          isAbandoned && 'opacity-60 grayscale',
        )}
      >
        {src ? (
          <img
            src={src}
            alt=""
            aria-hidden="true"
            draggable={false}
            className="no-drag size-full object-cover"
          />
        ) : (
          <PlatformBadge platform={task.platform} size="md" />
        )}
      </div>

      <div className="min-w-0 flex-1">
        <span className="block truncate text-[13.5px] font-medium leading-[18px] text-fg">
          {task.title}
        </span>

        {isActive && (
          <>
            <Progress
              value={progress.percent == null ? (waitingUntil == null ? null : 0) : percent}
              label={task.title}
              tone={waitingUntil == null ? 'live' : 'muted'}
              className="mt-1.5"
            />
            <span className={cn(LINE, 'mt-1')}>
              {/* Held to a width so the values after it do not shuffle sideways
                  every time a digit is added. */}
              {progress.percent != null && (
                <span className="min-w-[34px]">{Math.floor(percent)}%</span>
              )}
              {waitingUntil != null && (
                <WaitingForNetwork until={waitingUntil} wifi={progress.waitingForWifi === true} />
              )}
              {waitingUntil == null && !TRANSFER_STAGES.has(progress.stage) && (
                <span className="min-w-0 max-w-full truncate">
                  {t(`stage.${progress.stage}` as TranslationKey)}
                </span>
              )}
              {waitingUntil == null && progress.speedBps > 0 && (
                <>
                  <span className={cn(!IS_MOBILE && 'min-w-[64px]')}>
                    {formatSpeed(progress.speedBps)}
                  </span>
                  {progress.etaSec != null && (
                    // A phone has room for the time but not for the word.
                    <span>
                      {IS_MOBILE
                        ? formatEta(progress.etaSec)
                        : t('downloads.eta', { time: formatEta(progress.etaSec) })}
                    </span>
                  )}
                </>
              )}
            </span>
          </>
        )}

        {status === 'queued' && <span className={cn(LINE, 'mt-0.5')}>{t('downloads.queued')}</span>}

        {/* Held where it stopped: the bar stays, in the quiet fill, so the row
            does not jump when it is paused and resumed. */}
        {status === 'paused' && progress.percent != null && (
          <Progress value={percent} tone="muted" label={task.title} className="mt-1.5" />
        )}
        {status === 'paused' && (
          <span className={cn(LINE, progress.percent != null ? 'mt-1' : 'mt-0.5')}>
            <span>{t('downloads.paused')}</span>
            {progress.percent != null && <span>{Math.floor(percent)}%</span>}
            {progress.receivedBytes > 0 && (
              <span>
                {formatBytes(progress.receivedBytes)}
                {progress.totalBytes != null && ` / ${formatBytes(progress.totalBytes)}`}
              </span>
            )}
          </span>
        )}

        {isDone && (
          <span className={cn(LINE, 'mt-0.5')}>
            {file.problem ? (
              <span className="min-w-0 max-w-full truncate text-error">
                {t(PROBLEM_TEXT[file.problem])}
              </span>
            ) : (
              <>
                <span className="min-w-0 max-w-full truncate">{qualityText(task.formatLabel)}</span>
                {progress.totalBytes != null && progress.totalBytes > 0 && (
                  <span>{formatBytes(progress.totalBytes)}</span>
                )}
              </>
            )}
          </span>
        )}

        {status === 'failed' && (
          <div className="mt-0.5 flex items-baseline gap-2 text-[12.5px] leading-[18px]">
            <p className="min-w-0 truncate text-error">{errorTitle}</p>
            {technical && (
              <button
                type="button"
                onClick={() => setShowError((value) => !value)}
                aria-expanded={showError}
                // The padding is only there to be pressed; the negative margin
                // keeps it from making the row any taller.
                className="-my-2 shrink-0 rounded-[6px] py-2 text-fg-muted transition-colors duration-150 ease-out-quint hover:text-fg"
              >
                {t('downloads.details')}
              </button>
            )}
          </div>
        )}

        {status === 'canceled' && (
          <span className={cn(LINE, 'mt-0.5')}>{t('downloads.canceled')}</span>
        )}

        {/* A row that is over is a record, and the link is what it was a record
            of. One still under way is left to its bar and its numbers. */}
        {(isDone || isAbandoned) && task.url && <SourceLink url={task.url} className="mt-0.5" />}
      </div>
    </>
  );

  // The thumbnail and the text are one target, and the padding on the row's
  // left is inside it, so the whole row up to the actions opens the file. The
  // button lies over them rather than around them: the link under the title is
  // a button of its own, and one button may not hold another.
  const mainClass = cn(
    'relative flex min-w-0 flex-1 items-center py-2.5 pr-2',
    IS_MOBILE ? 'gap-3 pl-3' : 'gap-4 pl-4',
  );

  return (
    <motion.article
      // Layout animation measures the row on every render, and progress renders
      // it several times a second; a phone skips the glide.
      layout={IS_MOBILE ? false : 'position'}
      variants={LIST_ITEM}
      initial="initial"
      animate="animate"
      exit="exit"
      aria-label={task.title}
      className={cn(
        'group',
        (outputPath || details) &&
          'transition-colors duration-150 ease-out-quint hover:bg-surface-hover has-[[data-open]:active]:bg-surface-active',
      )}
    >
      <div className={cn('flex items-center', IS_MOBILE ? 'pr-1.5' : 'pr-3')}>
        <div className={mainClass}>
          {outputPath && (
            <button
              type="button"
              data-open=""
              onClick={file.open}
              aria-label={t('downloads.openFileNamed', { title: task.title })}
              className="absolute inset-0 cursor-pointer rounded-[12px]"
            />
          )}
          {details && (
            <button
              type="button"
              data-open=""
              onClick={details}
              aria-label={t('downloads.detailsOf', { title: task.title })}
              className="absolute inset-0 cursor-pointer rounded-[12px]"
            />
          )}
          {main}
        </div>

        <div
          className={cn(
            'flex shrink-0 items-center gap-0.5',
            // A row that is still doing something keeps its controls in view:
            // they belong to what is happening. A finished one is a record,
            // and an icon parked at the far end of it reads as unattached --
            // a short title leaves it stranded in the gap -- so those wait for
            // the pointer that is going to use them. A touch screen has no
            // pointer to wait for, so there they are always shown.
            (isDone || isAbandoned) &&
              'reveal-on-hover transition-opacity duration-150 ease-out-quint group-focus-within:opacity-100',
          )}
        >
          {/* A phone opens the window by pressing the row; the icon is for a
              pointer, which has the room for it. */}
          {details && !IS_MOBILE && (
            <IconButton
              icon={<Activity size={15} />}
              label={t('downloads.openDetails')}
              size={ACTION_SIZE}
              onClick={details}
            />
          )}
          {waitingUntil != null && (
            <IconButton
              icon={<RotateCw size={15} />}
              label={t('downloads.tryNow')}
              size={ACTION_SIZE}
              onClick={() => void ipc.retryWaitingDownloads()}
            />
          )}
          {/* A download waiting for a free slot can be sent to the front of
              the line, so it is the next to start. A pointer's alone: a phone
              row has room for two buttons beside a title that can be read. */}
          {status === 'queued' && onNext && !IS_MOBILE && (
            <IconButton
              icon={<ArrowUpToLine size={15} />}
              label={t('downloads.next')}
              size={ACTION_SIZE}
              onClick={() => onNext(task.id)}
            />
          )}
          {/* Waiting is not paused: one that is waiting is held with Pause,
              like one that is running. Resume used to stand on a waiting row,
              where the queue had nothing to resume and the press did nothing. */}
          {(isActive || status === 'queued') && (
            <IconButton
              icon={<Pause size={15} />}
              label={t('downloads.pause')}
              size={ACTION_SIZE}
              onClick={() => onPause(task.id)}
            />
          )}
          {status === 'paused' && (
            <IconButton
              icon={<Play size={15} />}
              label={t('downloads.resume')}
              size={ACTION_SIZE}
              onClick={() => onResume(task.id)}
            />
          )}
          {pickable && (
            <IconButton
              icon={<ListMusic size={15} />}
              label={t('song.pickAction')}
              size={ACTION_SIZE}
              onClick={openPicker}
            />
          )}
          {isAbandoned && (
            <IconButton
              icon={<RotateCw size={15} />}
              label={t('downloads.retry')}
              size={ACTION_SIZE}
              onClick={() => onRetry(task.id)}
            />
          )}
          {/* Share comes first, so the folder and the cross keep the places
              the pointer has learned. Neither is offered for a file that is
              known to be gone; the row itself stays pressable, so one that has
              been put back opens and clears the line. */}
          {outputPath && file.problem !== 'missing' && (
            <IconButton
              icon={<Share size={15} />}
              label={t('downloads.share')}
              size={ACTION_SIZE}
              onClick={file.share}
            />
          )}
          {/* On a phone this only opens the system's Downloads view, and
              pressing the row already opens the file; Share takes its place. */}
          {outputPath && file.problem !== 'missing' && !IS_MOBILE && (
            <IconButton
              icon={<FolderOpen size={15} />}
              label={t('downloads.showInFolder')}
              size={ACTION_SIZE}
              onClick={file.reveal}
            />
          )}
          {isDone || isAbandoned ? (
            <IconButton
              icon={<X size={15} />}
              label={t('downloads.remove')}
              size={ACTION_SIZE}
              onClick={() => onRemove(task.id)}
            />
          ) : (
            <IconButton
              icon={<X size={15} />}
              label={t('downloads.cancel')}
              size={ACTION_SIZE}
              onClick={() => onCancel(task.id)}
            />
          )}
        </div>
      </div>

      {pickable && (
        <SongPicker
          open={picking}
          onClose={() => setPicking(false)}
          song={song}
          loadError={songError}
          note={t(isDone ? 'song.pickNoteReplace' : 'song.pickNoteRetry')}
          onChoose={chooseSong}
        />
      )}

      <AnimatePresence initial={false}>
        {showError && technical && (
          <motion.div
            variants={COLLAPSE}
            initial="initial"
            animate="animate"
            exit="exit"
            className="overflow-hidden"
          >
            {/* The row has room for the title alone, and a link handed over
                from the browser lands here without passing Home's card -- so
                what to do about it is said here, above the engine's words. */}
            {copy && (
              <p className="selectable bg-surface-sunken px-4 pt-2.5 text-[12.5px] leading-relaxed text-fg-muted">
                {copy.message}
              </p>
            )}
            <pre
              className={cn(
                'selectable max-h-32 overflow-auto whitespace-pre-wrap break-words bg-surface-sunken px-4 pb-2.5 font-mono text-[12px] leading-relaxed text-fg-muted',
                copy ? 'pt-1.5' : 'pt-2.5',
              )}
            >
              {technical}
            </pre>
          </motion.div>
        )}
      </AnimatePresence>
    </motion.article>
  );
});
