import { openUrl } from '@tauri-apps/plugin-opener';
import { ExternalLink, Music, SearchX } from 'lucide-react';
import { useState } from 'react';

import { SongPicker } from '@/components/songs/SongPicker';
import { Button } from '@/components/ui/Button';
import { IconButton } from '@/components/ui/IconButton';
import { useThumbnail } from '@/hooks/useThumbnail';
import { useTranslation, type TranslationKey } from '@/i18n';
import { cn } from '@/lib/cn';
import { formatDuration } from '@/lib/format';
import * as ipc from '@/services/ipc';
import type { MatchConfidence, MediaMetadata, SongCandidate, SongInfo } from '@/types';

const CONFIDENCE: Record<MatchConfidence, { key: TranslationKey; className: string }> = {
  exact: { key: 'song.confidence.exact', className: 'bg-success-soft text-success' },
  likely: { key: 'song.confidence.likely', className: 'bg-accent-soft text-accent' },
  guess: { key: 'song.confidence.guess', className: 'bg-warning-soft text-warning' },
  picked: { key: 'song.confidence.picked', className: 'bg-accent-soft text-accent' },
};

interface SongMatchProps {
  /** The song's analysis; `song` is set. */
  metadata: MediaMetadata;
  song: SongInfo;
  /** The song read again with the recording chosen for it. */
  onChosen: (metadata: MediaMetadata) => void;
}

/**
 * The recording a song from Spotify was matched to, and how sure the match
 * is; or, when nothing was found, that it cannot be downloaded as it is.
 */
export function SongMatch({ metadata, song, onChosen }: SongMatchProps) {
  const { t } = useTranslation();
  const [picking, setPicking] = useState(false);
  const matched = song.matched;
  const { src } = useThumbnail(matched?.thumbnailUrl ?? null);

  const choose = async (choice: string, candidate: SongCandidate | null) => {
    const next = await ipc.chooseSong({
      url: metadata.canonicalUrl || metadata.url,
      entry: null,
      choice,
      candidate,
      turnedDown: matched?.url ?? null,
      taskId: null,
    });
    setPicking(false);
    if (next) onChosen(next);
  };

  const picker = (
    <SongPicker
      open={picking}
      onClose={() => setPicking(false)}
      song={song}
      note={t('song.pickNoteRetry')}
      onChoose={choose}
    />
  );

  if (song.notFound || !matched) {
    return (
      <div className="surface-card flex flex-col gap-3 rounded-[var(--radius-card)] p-4">
        <div className="flex items-start gap-3">
          <span
            aria-hidden="true"
            className="flex size-8 shrink-0 items-center justify-center rounded-[9px] bg-error-soft text-error"
          >
            <SearchX size={15} strokeWidth={2.2} />
          </span>
          <div className="min-w-0">
            <h3 className="text-[14px] font-semibold text-fg">{t('song.notFoundTitle')}</h3>
            <p className="mt-1 text-[13px] leading-relaxed text-fg-muted">{t('song.notFoundBody')}</p>
          </div>
        </div>
        <div>
          <Button variant="secondary" size="sm" onClick={() => setPicking(true)}>
            {t('song.pickYourself')}
          </Button>
        </div>
        {picker}
      </div>
    );
  }

  const confidence = CONFIDENCE[matched.confidence];
  const details = [matched.artists, matched.album, matched.durationSec != null ? formatDuration(matched.durationSec) : null]
    .filter(Boolean)
    .join(' · ');

  return (
    <div className="surface-card flex items-center gap-3 rounded-[var(--radius-card)] py-2.5 pl-2.5 pr-2">
      <span className="flex size-11 shrink-0 items-center justify-center overflow-hidden rounded-[9px] bg-surface-sunken">
        {src ? (
          <img src={src} alt="" aria-hidden="true" draggable={false} className="no-drag size-full object-cover" />
        ) : (
          <Music size={16} className="text-fg-faint" />
        )}
      </span>
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-1.5 text-[12px] text-fg-muted">
          <span>{t('song.found')}</span>
          <span className={cn('rounded-[5px] px-1.5 py-px text-[11px] font-medium', confidence.className)}>
            {t(confidence.key)}
          </span>
        </div>
        <p className="truncate text-[13.5px] font-medium text-fg">{matched.title}</p>
        {details && <p className="truncate text-[12.5px] text-fg-muted">{details}</p>}
      </div>
      <IconButton icon={<ExternalLink size={15} />} label={t('song.listen')} onClick={() => void openUrl(matched.url)} />
      <Button variant="ghost" size="sm" onClick={() => setPicking(true)}>
        {t('song.notThis')}
      </Button>
      {picker}
    </div>
  );
}
