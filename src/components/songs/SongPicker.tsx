import { openUrl } from '@tauri-apps/plugin-opener';
import { Check, ExternalLink, Link2, Music } from 'lucide-react';
import { useEffect, useState } from 'react';

import { Button } from '@/components/ui/Button';
import { IconButton } from '@/components/ui/IconButton';
import { InlineNotice } from '@/components/ui/InlineNotice';
import { Modal } from '@/components/ui/Modal';
import { Spinner } from '@/components/ui/Spinner';
import { TextInput } from '@/components/ui/TextInput';
import { useThumbnail } from '@/hooks/useThumbnail';
import { errorMessage, useTranslation } from '@/i18n';
import { cn } from '@/lib/cn';
import { formatDuration } from '@/lib/format';
import { IS_MOBILE } from '@/lib/platform';
import * as ipc from '@/services/ipc';
import type { SongCandidate, SongInfo } from '@/types';

interface SongPickerProps {
  open: boolean;
  onClose: () => void;
  /** The song with the recordings it may be; null while they are looked up. */
  song: SongInfo | null;
  /** Why the song could not be looked up. */
  loadError?: string | null;
  /** What choosing does. */
  note: string;
  onChoose: (choice: string, candidate: SongCandidate | null) => Promise<void>;
}

/**
 * Choosing a song's recording by hand: what the search turned up, best first,
 * each one to listen to before it is taken, and a YouTube link of one's own.
 */
export function SongPicker({ open, onClose, song, loadError, note, onChoose }: SongPickerProps) {
  const { t } = useTranslation();
  const [selected, setSelected] = useState<string | null>(null);
  const [pasted, setPasted] = useState('');
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  const current = song?.matched?.url ?? null;
  const candidates = song?.candidates ?? [];

  // Starts on the first that is not the current match, which is what is wrong.
  // The paste field shows only once the song has arrived, so this reset
  // never clears anything typed.
  useEffect(() => {
    if (!open) return;
    setPasted('');
    setFailure(null);
    setSelected(song?.candidates.find((candidate) => candidate.url !== song.matched?.url)?.url ?? null);
  }, [open, song]);

  const link = pasted.trim();
  const choice = link || selected;

  const choose = async () => {
    if (!choice) return;
    setBusy(true);
    setFailure(null);
    try {
      const listed = link ? null : (candidates.find((candidate) => candidate.url === choice) ?? null);
      await onChoose(choice, listed);
    } catch (error) {
      setFailure(errorMessage(ipc.toAppError(error), IS_MOBILE));
    } finally {
      setBusy(false);
    }
  };

  const heading = song ? [song.artists.join(', '), song.title].filter(Boolean).join(' – ') : undefined;

  return (
    <Modal
      open={open}
      onClose={busy ? () => {} : onClose}
      title={t('song.pickTitle')}
      description={heading}
      width={520}
      closeLabel={t('common.close')}
      footer={
        <>
          <Button variant="ghost" onClick={onClose} disabled={busy}>
            {t('common.cancel')}
          </Button>
          <Button variant="primary" loading={busy} disabled={!choice} onClick={() => void choose()}>
            {t('song.use')}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3 pb-2">
        {!song && !loadError && (
          <p className="flex items-center gap-2 py-6 text-[13px] text-fg-muted">
            <Spinner size={14} />
            {t('song.pickLoading')}
          </p>
        )}
        {loadError && <InlineNotice tone="error">{loadError}</InlineNotice>}

        {song && candidates.length === 0 && <p className="text-[13px] text-fg-muted">{t('song.pickEmpty')}</p>}

        {candidates.length > 0 && (
          <div role="radiogroup" aria-label={t('song.pickTitle')} className="flex max-h-[320px] flex-col gap-1 overflow-y-auto">
            {candidates.map((candidate) => (
              <CandidateRow
                key={candidate.url}
                candidate={candidate}
                current={candidate.url === current}
                on={!link && selected === candidate.url}
                onSelect={() => {
                  setPasted('');
                  setSelected(candidate.url);
                }}
              />
            ))}
          </div>
        )}

        {(song || loadError) && (
          <TextInput
            label={t('song.pasteLabel')}
            icon={<Link2 size={15} />}
            value={pasted}
            onChange={(event) => setPasted(event.target.value)}
            placeholder="https://www.youtube.com/watch?v=…"
            inputMode="url"
            spellCheck={false}
          />
        )}

        <p className="text-[12.5px] leading-snug text-fg-muted">
          {note} {t('song.pickNoteRemember')}
        </p>
        {failure && <InlineNotice tone="error">{failure}</InlineNotice>}
      </div>
    </Modal>
  );
}

function CandidateRow({
  candidate,
  current,
  on,
  onSelect,
}: {
  candidate: SongCandidate;
  current: boolean;
  on: boolean;
  onSelect: () => void;
}) {
  const { t } = useTranslation();
  const { src } = useThumbnail(candidate.thumbnailUrl);
  const details = [candidate.artists, candidate.album, candidate.durationSec != null ? formatDuration(candidate.durationSec) : null]
    .filter(Boolean)
    .join(' · ');

  return (
    <div
      className={cn(
        'flex items-center gap-1 rounded-[var(--radius-control)] pr-1.5',
        on ? 'bg-accent-soft' : 'hover:bg-fill',
      )}
    >
      <button
        type="button"
        role="radio"
        aria-checked={on}
        onClick={onSelect}
        className="flex min-w-0 flex-1 items-center gap-3 py-2 pl-2.5 text-left"
      >
        <span className="relative flex size-10 shrink-0 items-center justify-center overflow-hidden rounded-[8px] bg-surface-sunken">
          {src ? (
            <img src={src} alt="" aria-hidden="true" draggable={false} className="no-drag size-full object-cover" />
          ) : (
            <Music size={16} className="text-fg-faint" />
          )}
          {on && (
            <span className="absolute inset-0 flex items-center justify-center bg-accent/70 text-white">
              <Check size={18} strokeWidth={3} />
            </span>
          )}
        </span>
        <span className="min-w-0 flex-1">
          <span className="flex items-center gap-1.5">
            <span className={cn('truncate text-[13.5px] font-medium', on ? 'text-accent' : 'text-fg')}>
              {candidate.title}
            </span>
            <span className="shrink-0 rounded-[5px] bg-fill px-1.5 py-px text-[11px] font-medium text-fg-muted">
              {candidate.kind === 'song' ? t('song.kindSong') : t('song.kindVideo')}
            </span>
            {current && (
              <span className="shrink-0 rounded-[5px] bg-warning-soft px-1.5 py-px text-[11px] font-medium text-warning">
                {t('song.current')}
              </span>
            )}
          </span>
          {details && <span className="block truncate text-[12.5px] text-fg-muted">{details}</span>}
        </span>
      </button>
      <IconButton
        icon={<ExternalLink size={14} />}
        label={t('song.listen')}
        size="sm"
        onClick={() => void openUrl(candidate.url)}
      />
    </div>
  );
}
