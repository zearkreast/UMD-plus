/**
 * Display formatters. Everything here is pure so it can be unit tested without
 * a DOM, and every numeric readout is padded for tabular rendering rather than
 * changing width as digits change.
 */

const BYTE_UNITS = ['B', 'KB', 'MB', 'GB', 'TB'] as const;

/** 1 234 567 -> "1.18 MB". Uses binary units, which is what disks report. */
export function formatBytes(bytes: number | null | undefined, digits?: number): string {
  if (bytes == null || !Number.isFinite(bytes) || bytes < 0) return '--';
  if (bytes < 1) return '0 B';

  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < BYTE_UNITS.length - 1) {
    value /= 1024;
    unit += 1;
  }

  // Bytes and kilobytes read better without decimals; larger units need one or
  // two so a slowly growing number still visibly moves.
  const precision = digits ?? (unit <= 1 ? 0 : value >= 100 ? 0 : value >= 10 ? 1 : 2);
  return `${value.toFixed(precision)} ${BYTE_UNITS[unit]}`;
}

export function formatSpeed(bytesPerSecond: number | null | undefined): string {
  if (bytesPerSecond == null || !Number.isFinite(bytesPerSecond) || bytesPerSecond <= 0) {
    return '--';
  }
  return `${formatBytes(bytesPerSecond, bytesPerSecond >= 1024 * 1024 * 100 ? 0 : 1)}/s`;
}

/** Seconds -> "01:42" or "1:02:03". */
export function formatDuration(totalSeconds: number | null | undefined): string {
  if (totalSeconds == null || !Number.isFinite(totalSeconds) || totalSeconds < 0) return '--';

  const seconds = Math.floor(totalSeconds % 60);
  const minutes = Math.floor((totalSeconds / 60) % 60);
  const hours = Math.floor(totalSeconds / 3600);

  const mm = hours > 0 ? String(minutes).padStart(2, '0') : String(minutes);
  const ss = String(seconds).padStart(2, '0');
  return hours > 0 ? `${hours}:${mm}:${ss}` : `${mm}:${ss}`;
}

/**
 * A position in a file, to a tenth of a second.
 *
 * `formatDuration` rounds to whole seconds, which is right for "how long is
 * this" and wrong for a mark the user is placing: two marks a frame apart would
 * read as the same number, and the readout would sit still while the handle
 * moved. Minutes are always padded here, because this is read while it changes
 * and a field that grows a digit shifts everything beside it.
 */
export function formatTimecode(totalSeconds: number | null | undefined): string {
  if (totalSeconds == null || !Number.isFinite(totalSeconds) || totalSeconds < 0) return '--';

  // Rounded once, up front: rounding the parts separately turns 59.97 into
  // "0:60.0".
  const tenths = Math.round(totalSeconds * 10);
  const whole = Math.floor(tenths / 10);
  const tenth = tenths % 10;

  const seconds = whole % 60;
  const minutes = Math.floor(whole / 60) % 60;
  const hours = Math.floor(whole / 3600);

  const mm = String(minutes).padStart(2, '0');
  const ss = String(seconds).padStart(2, '0');
  return hours > 0 ? `${hours}:${mm}:${ss}.${tenth}` : `${mm}:${ss}.${tenth}`;
}

/**
 * A position, to the frame.
 *
 * `formatTimecode` resolves to tenths, which is finer than a person can place
 * a mark by hand and coarser than a frame: at 30 fps a tenth is three frames,
 * so stepping one frame at a time would leave the readout sitting still twice
 * out of three. This is the form an editor is read in -- mm:ss:ff, with the
 * frame counted from zero within its second.
 *
 * A file whose rate could not be read falls back to tenths rather than
 * inventing a rate, because a frame number computed from a guess is worse than
 * no frame number.
 *
 * The hour is always written, even at zero. Without it a twenty-second clip
 * reads "00:20:00", which is a perfectly good way of writing twenty minutes;
 * four groups can only be one thing.
 */
export function formatFrameTimecode(
  totalSeconds: number | null | undefined,
  fps: number | null | undefined,
): string {
  if (totalSeconds == null || !Number.isFinite(totalSeconds) || totalSeconds < 0) return '--';
  if (fps == null || !Number.isFinite(fps) || fps <= 0) return formatTimecode(totalSeconds);

  // Rounded to the frame first: rounding the seconds and the frame separately
  // turns the last frame of a second into frame 30 of that second.
  const frames = Math.round(totalSeconds * fps);
  // Seconds by the clock, not by a rounded rate: counting 30 frames to the
  // second of a 29.97 fps file reads an hour of it as 59:56.
  const whole = Math.floor(frames / fps + 1e-9);
  const frame = Math.min(Math.max(Math.round(frames - whole * fps), 0), Math.ceil(fps) - 1);

  const seconds = whole % 60;
  const minutes = Math.floor(whole / 60) % 60;
  const hours = Math.floor(whole / 3600);

  const mm = String(minutes).padStart(2, '0');
  const ss = String(seconds).padStart(2, '0');
  const ff = String(frame).padStart(2, '0');
  return `${hours}:${mm}:${ss}:${ff}`;
}

/**
 * ETA gets its own formatter: past an hour the exact seconds are noise, and a
 * missing estimate should read as unknown rather than "00:00".
 */
export function formatEta(seconds: number | null | undefined): string {
  if (seconds == null || !Number.isFinite(seconds) || seconds < 0) return '--';
  if (seconds >= 3600 * 24) return '> 1d';
  return formatDuration(Math.round(seconds));
}

export function formatCount(value: number | null | undefined): string {
  if (value == null || !Number.isFinite(value)) return '--';
  if (value < 1000) return String(Math.round(value));
  // Each unit is chosen by what the figure rounds to, not by the raw value:
  // 999,800 is "1M" rather than "1000K", and 9,980 is "10K" rather than
  // "10.0K". One decimal under ten of a unit, none from ten up.
  const units: [number, string][] = [
    [1_000_000_000, 'B'],
    [1_000_000, 'M'],
    [1000, 'K'],
  ];
  for (let index = units.length - 1; index >= 0; index -= 1) {
    const [size, suffix] = units[index]!;
    const scaled = value / size;
    const decimals = scaled < 9.95 ? 1 : 0;
    const shown = Number(scaled.toFixed(decimals));
    const next = units[index - 1];
    if (next && shown >= 1000) continue;
    return `${shown.toFixed(shown < 10 ? decimals : 0)}${suffix}`;
  }
  return String(value);
}

export function formatDate(timestampMs: number, locale: string): string {
  const date = new Date(timestampMs);
  if (Number.isNaN(date.getTime())) return '--';
  return new Intl.DateTimeFormat(locale, {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  }).format(date);
}

/** The time of day alone -- "14:05", or "2:05 PM" where the locale says so --
 *  for a row that sits under a heading naming its day. */
export function formatTime(timestampMs: number, locale: string): string {
  const date = new Date(timestampMs);
  if (Number.isNaN(date.getTime())) return '--';
  return new Intl.DateTimeFormat(locale, { hour: '2-digit', minute: '2-digit' }).format(date);
}

/**
 * The day alone, for a row too narrow for `formatDate`: "21 Sep", and the year
 * only once it is no longer this one.
 */
export function formatDay(timestampMs: number, locale: string): string {
  const date = new Date(timestampMs);
  if (Number.isNaN(date.getTime())) return '--';
  const sameYear = date.getFullYear() === new Date().getFullYear();
  return new Intl.DateTimeFormat(locale, {
    year: sameYear ? undefined : 'numeric',
    month: 'short',
    day: 'numeric',
  }).format(date);
}

/** "2026-09-07" or "20260907" as reported by sources -> localized short date. */
export function formatUploadDate(raw: string | null, locale: string): string | null {
  if (!raw) return null;
  // A bare date is a calendar day, not an instant. `new Date("2024-03-12")`
  // reads it as midnight UTC, which west of Greenwich is the evening before,
  // and the day shown came out one early. Built from its parts, it is local.
  const day = /^(\d{4})-?(\d{2})-?(\d{2})$/.exec(raw);
  const date = day ? new Date(Number(day[1]), Number(day[2]) - 1, Number(day[3])) : new Date(raw);
  if (Number.isNaN(date.getTime())) return null;
  return new Intl.DateTimeFormat(locale, { year: 'numeric', month: 'short', day: 'numeric' })
    .format(date);
}

export function formatBitrate(kbps: number | null | undefined): string | null {
  if (kbps == null || !Number.isFinite(kbps) || kbps <= 0) return null;
  return `${Math.round(kbps)} kbps`;
}

/** Strips the vendor detail off a codec id: "avc1.640028" -> "H.264". */
export function prettyCodec(codec: string | null | undefined): string | null {
  if (!codec || codec === 'none') return null;
  const base = codec.split('.')[0]?.toLowerCase() ?? '';
  const map: Record<string, string> = {
    avc1: 'H.264',
    avc3: 'H.264',
    h264: 'H.264',
    hev1: 'H.265',
    hvc1: 'H.265',
    h265: 'H.265',
    vp9: 'VP9',
    'vp09': 'VP9',
    vp8: 'VP8',
    av01: 'AV1',
    mp4a: 'AAC',
    aac: 'AAC',
    opus: 'Opus',
    vorbis: 'Vorbis',
    mp3: 'MP3',
    flac: 'FLAC',
    'ec-3': 'E-AC-3',
    'ac-3': 'AC-3',
    webp: 'WebP',
    webp_anim: 'WebP',
  };
  return map[base] ?? codec.split('.')[0]?.toUpperCase() ?? null;
}

/** Clamp a percentage into 0..100 and round to a tenth for smooth bars. */
export function clampPercent(value: number | null | undefined): number {
  if (value == null || !Number.isFinite(value)) return 0;
  return Math.min(100, Math.max(0, Math.round(value * 10) / 10));
}

export function truncateMiddle(text: string, max: number): string {
  if (text.length <= max) return text;
  const half = Math.floor((max - 1) / 2);
  return `${text.slice(0, half)}…${text.slice(text.length - half)}`;
}

/** Last path segment of a Windows or POSIX path. */
export function basename(path: string): string {
  const parts = path.split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

/** A file's extension, lower-cased and without its dot; empty when it has none. */
export function fileExtension(path: string): string {
  const name = basename(path);
  const dot = name.lastIndexOf('.');
  return dot > 0 ? name.slice(dot + 1).toLowerCase() : '';
}

export function dirname(path: string): string {
  const index = Math.max(path.lastIndexOf('\\'), path.lastIndexOf('/'));
  return index > 0 ? path.slice(0, index) : path;
}
