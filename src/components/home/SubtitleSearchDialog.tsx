import { useEffect, useMemo, useState } from 'react';

import { Check, Search } from '@/components/ui/icons';
import { Button } from '@/components/ui/Button';
import { Dropdown } from '@/components/ui/Dropdown';
import { InlineNotice } from '@/components/ui/InlineNotice';
import { Modal } from '@/components/ui/Modal';
import { Spinner } from '@/components/ui/Spinner';
import { TextInput } from '@/components/ui/TextInput';
import { errorMessage, useTranslation } from '@/i18n';
import { cn } from '@/lib/cn';
import { formatCount } from '@/lib/format';
import { IS_MOBILE } from '@/lib/platform';
import { guessSubtitleQuery } from '@/lib/subtitleQuery';
import * as ipc from '@/services/ipc';
import type { SubtitleHit, SubtitleQuery, SubtitleSearch } from '@/types';

const LANGUAGES = ['tr', 'en', 'de', 'fr', 'es', 'it', 'pt-BR', 'ru', 'ar', 'nl', 'pl', 'ja', 'ko', 'zh'];

const SOURCE_NAMES = { openSubtitles: 'OpenSubtitles', subdl: 'SubDL' } as const;

interface SubtitleSearchDialogProps {
  open: boolean;
  onClose: () => void;
  /** The video's title, which the search starts from. */
  title: string;
  onPick: (hit: SubtitleHit) => void;
}

/**
 * Searching the subtitle sites for a film or an episode and picking a file.
 * The name, year, season and episode start as guesses from the title and can
 * be put right before searching again.
 */
export function SubtitleSearchDialog({ open, onClose, title, onPick }: SubtitleSearchDialogProps) {
  const { t, language } = useTranslation();
  const [query, setQuery] = useState<SubtitleQuery>(() => guessSubtitleQuery(title, language));
  const [results, setResults] = useState<SubtitleSearch | null>(null);
  const [searching, setSearching] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [picked, setPicked] = useState<SubtitleHit | null>(null);

  const languageNames = useMemo(() => {
    const names = new Intl.DisplayNames([language], { type: 'language' });
    return LANGUAGES.map((code) => ({ value: code, label: names.of(code) ?? code }));
  }, [language]);

  const search = async (wanted: SubtitleQuery) => {
    setSearching(true);
    setFailure(null);
    setPicked(null);
    try {
      const found = await ipc.searchSubtitles(wanted);
      setResults(found);
      setPicked(found.hits[0] ?? null);
    } catch (error) {
      setResults(null);
      setFailure(errorMessage(ipc.toAppError(error), IS_MOBILE));
    } finally {
      setSearching(false);
    }
  };

  // Each opening starts from the title on screen, and searches at once.
  useEffect(() => {
    if (!open) return;
    const guess = guessSubtitleQuery(title, language);
    setQuery(guess);
    setResults(null);
    void search(guess);
  }, [open, title]);

  const number = (text: string) => {
    const value = Number.parseInt(text, 10);
    return Number.isFinite(value) && value > 0 ? value : null;
  };

  return (
    <Modal
      open={open}
      onClose={onClose}
      title={t('subsearch.title')}
      width={600}
      closeLabel={t('common.close')}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t('common.cancel')}
          </Button>
          <Button
            variant="primary"
            disabled={!picked}
            onClick={() => {
              if (picked) onPick(picked);
            }}
          >
            {t('subsearch.use')}
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-3 pb-2"
        onSubmit={(event) => {
          event.preventDefault();
          void search(query);
        }}
      >
        <div className="grid grid-cols-[minmax(0,1fr)_auto] items-end gap-2">
          <TextInput
            label={t('subsearch.name')}
            value={query.query}
            onChange={(event) => setQuery({ ...query, query: event.target.value })}
            spellCheck={false}
          />
          <Button type="submit" variant="secondary" icon={<Search size={14} />} loading={searching}>
            {t('subsearch.search')}
          </Button>
        </div>
        <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
          <TextInput
            label={t('subsearch.year')}
            inputMode="numeric"
            value={query.year ?? ''}
            onChange={(event) => setQuery({ ...query, year: number(event.target.value) })}
          />
          <TextInput
            label={t('subsearch.season')}
            inputMode="numeric"
            value={query.season ?? ''}
            onChange={(event) => setQuery({ ...query, season: number(event.target.value) })}
          />
          <TextInput
            label={t('subsearch.episode')}
            inputMode="numeric"
            value={query.episode ?? ''}
            onChange={(event) => setQuery({ ...query, episode: number(event.target.value) })}
          />
          <Dropdown
            label={t('subsearch.language')}
            value={query.language}
            options={languageNames}
            onChange={(value) => {
              const next = { ...query, language: value };
              setQuery(next);
              void search(next);
            }}
          />
        </div>

        {failure && <InlineNotice tone="error">{failure}</InlineNotice>}
        {results?.failures.map((failed) => (
          <InlineNotice key={failed.source} tone="error">
            {SOURCE_NAMES[failed.source]}: {failed.message}
          </InlineNotice>
        ))}

        {searching && !results && (
          <p className="flex items-center gap-2 py-4 text-[13px] text-fg-muted">
            <Spinner size={14} />
            {t('subsearch.searching')}
          </p>
        )}
        {results && results.hits.length === 0 && !searching && (
          <p className="py-2 text-[13px] text-fg-muted">{t('subsearch.none')}</p>
        )}

        {results && results.hits.length > 0 && (
          <div
            role="radiogroup"
            aria-label={t('subsearch.title')}
            className={cn('flex max-h-[300px] flex-col gap-1 overflow-y-auto', searching && 'opacity-60')}
          >
            {results.hits.map((hit) => (
              <HitRow
                key={`${hit.subtitle.source}:${hit.subtitle.id}`}
                hit={hit}
                on={picked === hit}
                onSelect={() => setPicked(hit)}
              />
            ))}
          </div>
        )}

        <p className="text-[12.5px] leading-snug text-fg-muted">{t('subsearch.note')}</p>
      </form>
    </Modal>
  );
}

function HitRow({ hit, on, onSelect }: { hit: SubtitleHit; on: boolean; onSelect: () => void }) {
  const { t } = useTranslation();
  const episode =
    hit.season != null ? `S${String(hit.season).padStart(2, '0')}${hit.episode != null ? `E${String(hit.episode).padStart(2, '0')}` : ''}` : null;
  const details = [
    hit.title && (hit.year ? `${hit.title} (${hit.year})` : hit.title),
    episode,
    SOURCE_NAMES[hit.subtitle.source],
    hit.downloads != null ? t('subsearch.downloads', { n: formatCount(hit.downloads) }) : null,
  ]
    .filter(Boolean)
    .join(' · ');

  return (
    <button
      type="button"
      role="radio"
      aria-checked={on}
      onClick={onSelect}
      className={cn(
        'flex w-full items-center gap-3 rounded-[var(--radius-control)] px-2.5 py-2 text-left',
        on ? 'bg-accent-soft' : 'hover:bg-fill',
      )}
    >
      <span
        aria-hidden="true"
        className={cn(
          'flex size-[20px] shrink-0 items-center justify-center rounded-full',
          on ? 'bg-accent text-white' : 'border-[1.5px] border-fg-faint',
        )}
      >
        {on && <Check size={12} />}
      </span>
      <span className="min-w-0 flex-1">
        <span className={cn('block truncate text-[13px] font-medium', on ? 'text-accent' : 'text-fg')}>
          {hit.release || t('subsearch.unnamed')}
        </span>
        <span className="flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-[12px] text-fg-muted">
          <span className="truncate">{details}</span>
          {hit.trusted && (
            <span className="rounded-[5px] bg-success-soft px-1.5 py-px text-[11px] font-medium text-success">
              {t('subsearch.trusted')}
            </span>
          )}
          {hit.machine && (
            <span className="rounded-[5px] bg-warning-soft px-1.5 py-px text-[11px] font-medium text-warning">
              {t('subsearch.machine')}
            </span>
          )}
          {hit.hearingImpaired && (
            <span className="rounded-[5px] bg-fill px-1.5 py-px text-[11px] font-medium">{t('subsearch.hearingImpaired')}</span>
          )}
        </span>
      </span>
    </button>
  );
}
