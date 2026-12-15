import { Eye, Heart, ImageOff, Images, ListVideo, Music, Radio } from '@/components/ui/icons';
import { InlineNotice } from '@/components/ui/InlineNotice';
import { PlatformBadge } from '@/components/ui/PlatformBadge';
import { useThumbnail } from '@/hooks/useThumbnail';
import { useTranslation, type TranslationKey } from '@/i18n';
import { cn } from '@/lib/cn';
import { formatCount, formatDuration, formatUploadDate } from '@/lib/format';
import type { MediaMetadata } from '@/types';

/** The readers' warnings, as `providers/instagram.rs`, `providers/threads.rs` and `providers/spotify` name them. */
const READER_WARNINGS: [string, TranslationKey][] = [
  ['instagramSignIn', 'preview.warningInstagramSignIn'],
  ['instagramPartial', 'preview.warningInstagramPartial'],
  ['instagramPaused', 'preview.warningInstagramPaused'],
  ['threadsSignIn', 'preview.warningThreadsSignIn'],
  ['threadsPartial', 'preview.warningThreadsPartial'],
  ['threadsPaused', 'preview.warningThreadsPaused'],
  ['spotifyLimited', 'preview.warningSpotifyLimited'],
  ['spotifyPartial', 'preview.warningSpotifyPartial'],
];

/** A fact laid over the thumbnail: the running time, "live", the item count.
 *  Also the running time on a tile of the grid a carousel is picked from. */
export const CHIP =
  'absolute flex items-center gap-1 rounded-[7px] bg-black/60 px-1.5 py-0.5 text-[12px] font-semibold text-white backdrop-blur-md';

export function MediaPreviewCard({ metadata }: { metadata: MediaMetadata }) {
  const { t, language } = useTranslation();
  const { src, loading, failed } = useThumbnail(metadata.thumbnailUrl);

  const uploaded = formatUploadDate(metadata.uploadDate, language);
  const isAudio = metadata.mediaKind === 'audio';
  // A photo is shown whole: cropping a portrait picture to fill a 16:9 frame
  // would preview something other than what gets downloaded.
  const isPhoto =
    metadata.formats.some((format) => format.kind === 'image') &&
    !metadata.formats.some((format) => format.hasVideo);
  // An album cover is square, and cropping it into a wide frame would cut the
  // artwork in half.
  const isCover = metadata.platform === 'spotify';
  const songs = metadata.tracks.length;

  return (
    <article className="overflow-hidden rounded-[var(--radius-card)] surface-card">
      <div className="relative aspect-video w-full overflow-hidden bg-surface-sunken">
        {loading && <div aria-hidden="true" className="skeleton absolute inset-0" />}

        {src && (
          <img
            src={src}
            alt=""
            draggable={false}
            className={cn('no-drag size-full', isPhoto || isCover ? 'object-contain' : 'object-cover')}
            // Decorative: the title beneath carries the meaning.
            aria-hidden="true"
          />
        )}

        {(failed || (!src && !loading)) && (
          <div className="flex size-full flex-col items-center justify-center gap-2 text-fg-faint">
            {isAudio ? <Music size={26} /> : <ImageOff size={24} />}
          </div>
        )}

        {/* The chips carry their own dark backing, so they read over a bright
            frame without a scrim dimming the picture. */}
        {metadata.isLive ? (
          <span className={cn(CHIP, 'bottom-2.5 right-2.5')}>
            <Radio size={12} />
            {t('preview.live')}
          </span>
        ) : (
          metadata.durationSec != null && (
            <span className={cn(CHIP, 'tabular bottom-2.5 right-2.5')}>
              {formatDuration(metadata.durationSec)}
            </span>
          )
        )}

        {metadata.listing ? (
          <span className={cn(CHIP, 'left-2.5 top-2.5')}>
            <ListVideo size={12} />
            {t('preview.videos', { n: metadata.entryCount ?? songs })}
          </span>
        ) : songs > 0 ? (
          <span className={cn(CHIP, 'left-2.5 top-2.5')}>
            <Music size={12} />
            {songs === 1 ? t('preview.song') : t('preview.songs', { n: songs })}
          </span>
        ) : (
          metadata.entryCount != null &&
          metadata.entryCount > 1 && (
            <span className={cn(CHIP, 'left-2.5 top-2.5')}>
              <Images size={12} />
              {t('preview.entries', { n: metadata.entryCount })}
            </span>
          )
        )}
      </div>

      <div className="p-4">
        <h3 className="line-clamp-2 text-[16px] font-semibold leading-snug tracking-[-0.015em] text-fg">
          {metadata.title}
        </h3>

        {/* Set apart by the gap alone; the icons already mark where one figure
            ends and the next begins. */}
        <div className="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-[12.5px] text-fg-muted">
          <span className="flex items-center gap-1.5">
            {/* The name is right beside it, so the tile need not say it again. */}
            <span aria-hidden="true" className="flex">
              <PlatformBadge platform={metadata.platform} size="sm" />
            </span>
            {metadata.platformLabel}
          </span>

          {metadata.creator && <span className="truncate">{metadata.creator}</span>}

          {metadata.viewCount != null && (
            <span className="tabular flex items-center gap-1">
              <Eye size={13} />
              {formatCount(metadata.viewCount)}
            </span>
          )}

          {metadata.likeCount != null && (
            <span className="tabular flex items-center gap-1">
              <Heart size={13} />
              {formatCount(metadata.likeCount)}
            </span>
          )}

          {uploaded && <span>{uploaded}</span>}
        </div>

        {/* Notes the source itself could not tell us: that no provider
            recognised the site, so the result is a best-effort read of the
            page's own tags, or how far an Instagram account or a playlist
            was read. */}
        {metadata.warnings.includes('generic') && (
          <InlineNotice className="mt-3">{t('preview.warningGeneric')}</InlineNotice>
        )}
        {READER_WARNINGS.filter(([code]) => metadata.warnings.includes(code)).map(([code, key]) => (
          <InlineNotice key={code} className="mt-3">
            {t(key)}
          </InlineNotice>
        ))}
      </div>
    </article>
  );
}
