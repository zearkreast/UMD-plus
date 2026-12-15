import { AnimatePresence, motion } from 'motion/react';
import { memo, useCallback, useEffect, useMemo, useRef, useState } from 'react';

import {
  AllMedia,
  Check,
  ChevronDown,
  Download,
  FolderOpen,
  History,
  MEDIA_ICONS,
  Search,
  Share,
  Trash,
  X,
} from '@/components/ui/icons';
import { Button } from '@/components/ui/Button';
import { Dropdown } from '@/components/ui/Dropdown';
import { EmptyState } from '@/components/ui/EmptyState';
import { IconButton } from '@/components/ui/IconButton';
import { InlineNotice } from '@/components/ui/InlineNotice';
import { ListGroup, ROW_LINE } from '@/components/ui/ListGroup';
import { PageHeader } from '@/components/ui/PageHeader';
import { PlatformBadge } from '@/components/ui/PlatformBadge';
import { Segmented } from '@/components/ui/Segmented';
import { SourceLink } from '@/components/ui/SourceLink';
import { TextInput } from '@/components/ui/TextInput';
import { useDebouncedValue } from '@/hooks/useDebouncedValue';
import { useFileActions } from '@/hooks/useFileActions';
import { useMomentary } from '@/hooks/useMomentary';
import { useThumbnail } from '@/hooks/useThumbnail';
import { errorCopy, useTranslation } from '@/i18n';
import { cn } from '@/lib/cn';
import { PROBLEM_TEXT } from '@/lib/fileProblem';
import { formatBytes, formatTime } from '@/lib/format';
import { groupByDay } from '@/lib/historyGroups';
import { COLLAPSE, LIST_ITEM } from '@/lib/motion';
import { IS_MOBILE } from '@/lib/platform';
import { platformPresentation } from '@/lib/platforms';
import { qualityText } from '@/lib/qualityLabel';
import * as ipc from '@/services/ipc';
import { useQueueStore } from '@/stores/useQueueStore';
import type { AppErrorInfo, HistoryEntry, PlatformId } from '@/types';
import { ClearHistoryModal } from './ClearHistoryModal';

const PAGE_SIZE = 60;
/** The most rows `list_history` returns at once. Keep in sync with commands.rs. */
const MAX_ROWS = 500;

/** Where a row's text starts: its padding, the 72px thumbnail, the gap. */
const TEXT_INSET = IS_MOBILE ? 96 : 104;

/** 30px under a pointer, 36px under a fingertip. */
const ACTION_SIZE = IS_MOBILE ? 'sm' : 'md';

/**
 * How a removed row leaves. The desktop lifts it out of the flow, so the rows
 * under it glide up while it fades. A phone skips the glide (see the row's
 * `layout`), and lifted out there the row would fade over the one that jumped
 * into its place -- so it fades where it stands, and the gap closes after.
 */
const LEAVING = IS_MOBILE ? 'sync' : 'popLayout';

/**
 * Queue an entry again. Resolves to the failure, if there was one, so the row
 * that asked can say so itself.
 */
async function redownload(entry: HistoryEntry): Promise<AppErrorInfo | null> {
  // Re-run the exact request that produced this file when it was recorded;
  // otherwise fall back to a best-quality request for the same URL.
  const request = entry.request ?? {
    url: entry.url,
    mode: 'video' as const,
    quality: { type: 'best' as const },
    videoFormatId: null,
    audioFormatId: null,
    container: null,
    watermark: 'any' as const,
    outputDir: null,
    title: entry.title,
    thumbnailUrl: entry.thumbnailUrl,
    platform: entry.platform,
  };

  try {
    await ipc.enqueueDownload(request);
    return null;
  } catch (error) {
    return ipc.toAppError(error);
  }
}

/**
 * The history itself: its search, its rows, what can be done to them, and what
 * it says when there are none. The desktop gives it a screen of its own (see
 * `HistoryPage`), where the search and the clear button share the screen's
 * title bar; a phone shows it as the second half of Downloads, under the
 * control that switches to it, so there it brings no title.
 */
export function HistoryList({
  onGoHome,
  title,
}: {
  onGoHome: () => void;
  /** The desktop's title, when it is more than the word History. */
  title?: React.ReactNode;
}) {

  const { t, language } = useTranslation();
  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  const [total, setTotal] = useState(0);
  // Whether the last page read came back full, so there may be more after it.
  const [hasMore, setHasMore] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [query, setQuery] = useState('');
  const [loading, setLoading] = useState(true);
  const [confirmClear, setConfirmClear] = useState(false);
  const [collapsedDays, setCollapsedDays] = useState<Record<string, boolean>>({});

  const debouncedQuery = useDebouncedValue(query, 220);

  // Reveal matches across every day when a new search starts.
  useEffect(() => {
    if (debouncedQuery.trim()) setCollapsedDays({});
  }, [debouncedQuery]);

  const toggleDay = useCallback((key: string) => {
    setCollapsedDays((current) => ({ ...current, [key]: !current[key] }));
  }, []);

  // What of the history is listed: every kind from every site, newest first,
  // until one of the three says otherwise.
  const [kind, setKind] = useState<'all' | 'video' | 'audio' | 'image'>('all');
  const [platform, setPlatform] = useState<PlatformId | 'all'>('all');
  const [order, setOrder] = useState<'newest' | 'oldest'>('newest');
  const [platforms, setPlatforms] = useState<PlatformId[]>([]);
  const filtered = kind !== 'all' || platform !== 'all';
  const filter = useMemo<ipc.HistoryFilter>(
    () => ({
      kind: kind === 'all' ? null : kind,
      platform: platform === 'all' ? null : platform,
      oldestFirst: order === 'oldest',
    }),
    [kind, platform, order],
  );
  /** The search and the filter together: a change to either starts a new list. */
  const listed = `${debouncedQuery}|${kind}|${platform}|${order}`;

  // How many rows are showing, so reading the list again -- after a download
  // finishes -- keeps the pages already opened instead of folding back to one.
  const shownRef = useRef(0);
  shownRef.current = entries.length;
  const queryRef = useRef(listed);
  // Only the latest read may land: a slower answer to an older search or
  // filter would otherwise replace the newer one.
  const requestRef = useRef(0);

  const refresh = useCallback(async () => {
    const request = ++requestRef.current;
    setLoading(true);
    // A new search starts from its first page; the same one keeps its length.
    const sameQuery = queryRef.current === listed;
    queryRef.current = listed;
    const limit = sameQuery ? Math.min(MAX_ROWS, Math.max(PAGE_SIZE, shownRef.current)) : PAGE_SIZE;
    try {
      const [rows, count] = await Promise.all([
        ipc.listHistory(debouncedQuery || undefined, limit, 0, filter),
        ipc.countHistory(),
      ]);
      if (request !== requestRef.current) return;
      setEntries(rows);
      setTotal(count);
      // Read with the list, so a site's first download turns up among them.
      void ipc.historyPlatforms().then(setPlatforms, () => {});
      setHasMore(rows.length === limit);
    } finally {
      if (request === requestRef.current) setLoading(false);
    }
  }, [debouncedQuery, filter, listed]);

  // The history used to stop at its first sixty rows, with nothing to say
  // there were more: older downloads could be found only by searching.
  const loadMore = async () => {
    if (loadingMore) return;
    const request = ++requestRef.current;
    setLoadingMore(true);
    try {
      const rows = await ipc.listHistory(debouncedQuery || undefined, PAGE_SIZE, entries.length, filter);
      if (request !== requestRef.current) return;
      setEntries((current) => {
        const known = new Set(current.map((row) => row.id));
        return [...current, ...rows.filter((row) => !known.has(row.id))];
      });
      setHasMore(rows.length === PAGE_SIZE);
    } finally {
      setLoadingMore(false);
    }
  };

  // Read again whenever a download finishes, so one that lands while the
  // screen is open turns up in it. A count rather than the list, which
  // changes several times a second while anything is downloading.
  const finished = useQueueStore(
    (state) => state.tasks.filter((task) => task.status === 'completed').length,
  );

  useEffect(() => {
    void refresh();
  }, [refresh, finished]);

  const groups = useMemo(
    () =>
      groupByDay(entries, (entry) => entry.createdAt, new Date(), language, {
        today: t('history.today'),
        yesterday: t('history.yesterday'),
      }),
    [entries, language, t],
  );

  // Stable, so typing in the search field does not re-render every row.
  const remove = useCallback(async (id: number) => {
    await ipc.deleteHistoryEntry(id);
    setEntries((rows) => rows.filter((row) => row.id !== id));
    setTotal((value) => Math.max(0, value - 1));
  }, []);

  // The list is read again with the search it already had. After a partial
  // clear the rows that went leave with the same exit as a single removal;
  // when nothing is left the group gives way to the empty state at once.
  const cleared = () => {
    setConfirmClear(false);
    void refresh();
  };

  const isEmpty = !loading && entries.length === 0;

  const search = (
    <TextInput
      value={query}
      onChange={(event) => setQuery(event.target.value)}
      placeholder={t('history.search')}
      icon={<Search size={15} />}
      aria-label={t('history.search')}
    />
  );

  const historyActions = (
    <>
      <div className={title ? 'w-[190px]' : 'w-[240px]'}>{search}</div>
      {total > 0 && (
        <Button size="sm" variant="ghost" icon={<Trash size={15} />} onClick={() => setConfirmClear(true)}>
          {t('history.clearAll')}
        </Button>
      )}
    </>
  );

  return (
    <>
      {IS_MOBILE ? (
        // The control above already says this is the history; the field gets
        // the line. Temizle sits where the Sürüyor half's does, in its words
        // and its style, so switching halves leaves it in place.
        <div className="flex items-center gap-1.5 pb-3">
          <div className="min-w-0 flex-1">{search}</div>
          {total > 0 && (
            <Button
              size="sm"
              variant="ghost"
              aria-label={t('history.clearAll')}
              onClick={() => setConfirmClear(true)}
            >
              {t('history.clear')}
            </Button>
          )}
        </div>
      ) : (
        <PageHeader title={title ?? t('history.title')} actions={historyActions} />
      )}

      {/* Shown once there is a history to narrow down, and kept while a
          filter is what emptied the list -- or there would be no way back. */}
      {(total > 0 || filtered) && (
        // Wrapped on a phone, the kinds shrink to their labels and the menus
        // drift to the right edge, so there they stack at full width.
        <div
          className={cn(
            'mb-4 flex gap-2',
            IS_MOBILE ? 'flex-col gap-3' : 'flex-wrap items-center',
          )}
        >
          <Segmented
            size="sm"
            label={t('history.kind')}
            value={kind}
            onChange={setKind}
            className={IS_MOBILE ? 'w-full' : undefined}
            options={[
              { value: 'all', label: t('history.kindAll'), icon: AllMedia },
              { value: 'video', label: t('convert.kind.video'), icon: MEDIA_ICONS.video },
              { value: 'audio', label: t('convert.kind.audio'), icon: MEDIA_ICONS.audio },
              { value: 'image', label: t('convert.kind.image'), icon: MEDIA_ICONS.image },
            ]}
          />
          <div className={cn('flex items-center gap-2', !IS_MOBILE && 'ml-auto')}>
            {platforms.length > 1 && (
              <div className={IS_MOBILE ? 'min-w-0 flex-1' : 'w-[150px]'}>
                <Dropdown
                  label={t('history.site')}
                  value={platform}
                  onChange={setPlatform}
                  options={[
                    { value: 'all' as const, label: t('history.siteAll') },
                    ...platforms.map((id) => ({ value: id, label: platformPresentation(id).label })),
                  ]}
                />
              </div>
            )}
            <div className={IS_MOBILE ? 'min-w-0 flex-1' : 'w-[130px]'}>
              <Dropdown
                label={t('history.order')}
                value={order}
                onChange={setOrder}
                options={[
                  { value: 'newest' as const, label: t('history.newest') },
                  { value: 'oldest' as const, label: t('history.oldest') },
                ]}
              />
            </div>
          </div>
        </div>
      )}

      {isEmpty && (
        <EmptyState
          icon={debouncedQuery || filtered ? Search : History}
          title={
            debouncedQuery
              ? t('history.noResults', { query: debouncedQuery })
              : filtered
                ? t('history.noneOfKind')
                : t('history.emptyTitle')
          }
          body={debouncedQuery || filtered ? undefined : t('history.emptyBody')}
          action={
            debouncedQuery || filtered ? (
              <Button
                variant="secondary"
                onClick={() => {
                  setQuery('');
                  setKind('all');
                  setPlatform('all');
                }}
              >
                {t('input.clear')}
              </Button>
            ) : (
              <Button variant="secondary" onClick={onGoHome}>
                {t('downloads.goHome')}
              </Button>
            )
          }
        />
      )}

      {/* A collapsible run of rows for each day, under the day's name. */}
      {groups.length > 0 && (
        <div className="flex flex-col gap-4">
          {groups.map((group) => {
            const collapsed = Boolean(collapsedDays[group.key]);
            const panelId = `history-day-${group.key}`;
            return (
              <section key={group.key} aria-label={group.label}>
                <button
                  type="button"
                  onClick={() => toggleDay(group.key)}
                  aria-expanded={!collapsed}
                  aria-controls={panelId}
                  aria-label={t(collapsed ? 'history.expandDay' : 'history.collapseDay', {
                    day: group.label,
                  })}
                  className={cn(
                    'flex w-full cursor-pointer items-center gap-2 rounded-[10px] px-3 text-left',
                    'transition-colors duration-150 ease-out-quint',
                    'hover:bg-fill active:bg-fill-active',
                    'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent',
                    IS_MOBILE ? 'min-h-[44px] py-2' : 'min-h-[34px] py-1.5',
                    !collapsed && 'mb-1.5',
                  )}
                >
                  <ChevronDown
                    size={15}
                    aria-hidden="true"
                    className={cn(
                      'shrink-0 text-fg-muted transition-transform duration-150 ease-out-quint',
                      collapsed && '-rotate-90',
                    )}
                  />
                  <span className="truncate text-[13px] font-semibold tracking-[0.01em] text-fg-muted">
                    {group.label}
                  </span>
                  <span className="tabular ml-auto shrink-0 rounded-full bg-fill px-2 py-0.5 text-[11.5px] font-medium text-fg-muted">
                    {group.items.length}
                  </span>
                </button>

                <AnimatePresence initial={false}>
                  {!collapsed && (
                    <motion.div
                      id={panelId}
                      variants={COLLAPSE}
                      initial="initial"
                      animate="animate"
                      exit="exit"
                      className="overflow-hidden"
                    >
                      <ListGroup inset={TEXT_INSET} className="relative">
                        <AnimatePresence initial={false} mode={LEAVING}>
                          {group.items.map((entry) => (
                            <HistoryRow key={entry.id} entry={entry} onRemove={remove} />
                          ))}
                        </AnimatePresence>
                      </ListGroup>
                    </motion.div>
                  )}
                </AnimatePresence>
              </section>
            );
          })}
        </div>
      )}

      {hasMore && entries.length > 0 && (
        <div className="mt-5 flex flex-col items-center gap-1.5">
          <Button variant="secondary" loading={loadingMore} onClick={() => void loadMore()}>
            {t('history.showMore')}
          </Button>
          {!debouncedQuery && !filtered && total > entries.length && (
            <span className="tabular text-[12px] text-fg-faint">
              {t('history.showing', { shown: entries.length, total })}
            </span>
          )}
        </div>
      )}

      <ClearHistoryModal
        open={confirmClear}
        onClose={() => setConfirmClear(false)}
        onCleared={cleared}
      />
    </>
  );
}

const LINE = cn(ROW_LINE, 'mt-0.5 gap-x-3');

/**
 * The same row the Downloads list is made of: a file that is still there opens
 * when the row is pressed, and the second line carries everything else.
 */
const HistoryRow = memo(function HistoryRow({
  entry,
  onRemove,
}: {
  entry: HistoryEntry;
  onRemove: (id: number) => void;
}) {
  const { t, language } = useTranslation();
  const { src } = useThumbnail(entry.thumbnailUrl);

  const [busy, setBusy] = useState(false);
  const [requeued, markRequeued] = useMomentary();
  const [failure, setFailure] = useState<AppErrorInfo | null>(null);
  const file = useFileActions(entry.fileExists ? entry.filePath : null);

  // Nothing pops up to say the entry was queued or was not. The button turns
  // into a check for a moment, and a failure is written into the row.
  const handleRedownload = async () => {
    setBusy(true);
    setFailure(null);
    const error = await redownload(entry);
    setBusy(false);
    if (error) {
      setFailure(error);
      return;
    }
    markRequeued();
  };

  // In the user's language, as Home and the Downloads list say it: the
  // dictionary's pair for the code, the backend's English only as a fallback.
  // This row used to set a translated title beside the English message.
  const failureCopy = failure ? errorCopy(failure, IS_MOBILE) : null;

  // The backend said whether the file was there when the page was read. It can
  // have gone since, and pressing the row is what finds that out, so being told
  // it is gone moves the row to the state it should already have been in. Any
  // other refusal leaves the file where it is and says which press failed.
  const exists = entry.fileExists && file.problem !== 'missing';

  const main = (
    <>
      <div
        className={cn(
          'flex h-11 w-[72px] shrink-0 items-center justify-center overflow-hidden',
          'rounded-[var(--radius-thumb)] bg-surface-sunken ring-1 ring-inset ring-[var(--border)]',
          !exists && 'opacity-60 grayscale',
        )}
      >
        {src ? (
          <img src={src} alt="" aria-hidden="true" draggable={false} className="no-drag size-full object-cover" />
        ) : (
          <PlatformBadge platform={entry.platform} size="md" />
        )}
      </div>

      <div className="min-w-0 flex-1">
        <span className="block truncate text-[13.5px] font-medium leading-[18px] text-fg">
          {entry.title}
        </span>
        {exists && file.problem ? (
          <span className={LINE}>
            <span className="min-w-0 max-w-full truncate text-error">
              {t(PROBLEM_TEXT[file.problem])}
            </span>
          </span>
        ) : exists ? (
          <span className={LINE}>
            {/* The day is the heading above, so the row gives the time of it. */}
            <span>{formatTime(entry.createdAt, language)}</span>
            <span>{qualityText(entry.qualityLabel)}</span>
            <span>{entry.container.toUpperCase()}</span>
            {entry.fileSize != null && <span>{formatBytes(entry.fileSize)}</span>}
          </span>
        ) : (
          <span className={LINE}>
            <span className="min-w-0 max-w-full truncate">{t('file.missing')}</span>
          </span>
        )}
        {/* Kept when the file is gone too, when it is all there is to go back
            to. */}
        {entry.url && <SourceLink url={entry.url} className="mt-0.5" />}
      </div>
    </>
  );

  // The button that opens the file lies over the row rather than around it,
  // because the link under the title is a button of its own; see DownloadCard.
  const mainClass = cn(
    'relative flex min-w-0 flex-1 items-center py-2.5 pr-2',
    IS_MOBILE ? 'gap-3 pl-3' : 'gap-4 pl-4',
  );

  const redownloadButton = (
    <IconButton
      icon={
        requeued ? <Check size={15} className="text-success" /> : <Download size={17} />
      }
      label={t('history.redownload')}
      size={ACTION_SIZE}
      disabled={busy}
      onClick={() => void handleRedownload()}
    />
  );

  const removeButton = (
    <IconButton
      icon={<X size={17} />}
      label={t('history.delete')}
      size={ACTION_SIZE}
      onClick={() => onRemove(entry.id)}
    />
  );

  // A row at rest is the record and nothing else. An icon parked at the far
  // end of every row reads as unattached to it -- a short title leaves it
  // stranded in the gap -- so the actions wait for the pointer that is going
  // to use them. They stay in view while the check mark is showing, so the
  // answer to a click does not fade out with the pointer, and a touch screen
  // has no pointer to wait for, so there they are simply always there.
  const quiet = cn(
    'reveal-on-hover flex shrink-0 items-center gap-0.5 transition-opacity duration-150 ease-out-quint',
    'group-focus-within:opacity-100',
    requeued && 'opacity-100!',
  );

  return (
    <motion.article
      // A layout animation measures every row in the list whenever one of them
      // changes; a phone skips the glide, as the Downloads rows do.
      layout={IS_MOBILE ? false : 'position'}
      variants={LIST_ITEM}
      initial="initial"
      animate="animate"
      exit="exit"
      aria-label={entry.title}
      className={cn(
        'group',
        exists &&
          'transition-colors duration-150 ease-out-quint hover:bg-surface-hover has-[[data-open]:active]:bg-surface-active',
      )}
    >
      <div className={cn('flex items-center', IS_MOBILE ? 'pr-1.5' : 'pr-3')}>
        <div className={mainClass}>
          {exists && (
            <button
              type="button"
              data-open=""
              onClick={file.open}
              aria-label={t('downloads.openFileNamed', { title: entry.title })}
              className="absolute inset-0 cursor-pointer rounded-[12px]"
            />
          )}
          {main}
        </div>

        <div className={quiet}>
          {/* Share comes first, so the buttons that were here before keep
              their places. */}
          {exists && (
            <IconButton
              icon={<Share size={17} />}
              label={t('downloads.share')}
              size={ACTION_SIZE}
              onClick={file.share}
            />
          )}
          {/* On a phone this only opens the system's Downloads view, and
              pressing the row already opens the file. */}
          {exists && !IS_MOBILE && (
            <IconButton
              icon={<FolderOpen size={17} />}
              label={t('downloads.showInFolder')}
              size={ACTION_SIZE}
              onClick={file.reveal}
            />
          )}
          {/* A phone row has room for two buttons beside a title that can
              still be read, and a third would leave it a few letters wide: a
              file that is there is shared, one that is gone is fetched again. */}
          {(!IS_MOBILE || !exists) && redownloadButton}
          {removeButton}
        </div>
      </div>

      {failure && (
        <div className="pb-2.5 pr-4" style={{ paddingLeft: TEXT_INSET }}>
          <InlineNotice tone="error">
            {failureCopy?.title}. {failureCopy?.message}
          </InlineNotice>
        </div>
      )}

      <span role="status" className="sr-only">
        {requeued ? t('history.requeued') : ''}
      </span>
    </motion.article>
  );
});
