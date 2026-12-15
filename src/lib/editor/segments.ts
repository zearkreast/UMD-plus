/**
 * What survives the cut, as a list rather than as a pair of marks.
 *
 * The obvious model -- an in point, an out point and a set of split positions,
 * with the dropped pieces held as indexes into it -- falls apart the moment a
 * new split is made: every index after it shifts by one, and the pieces the
 * user had already thrown away quietly become different pieces. Keeping the
 * kept ranges themselves, each with an identity of its own, means a split is a
 * replacement and a deletion is a removal, and neither can disturb anything it
 * did not touch. It is also exactly what the export asks for.
 *
 * Everything here is pure and total: a call that cannot be honoured returns the
 * list it was given, so a caller never has to check before asking.
 */

import type { EditSegment } from '@/types';

/** A kept range, with the identity that makes it survive its neighbours. */
export interface Cut extends EditSegment {
  id: string;
}

/**
 * The shortest piece worth keeping. Matches the floor the backend enforces, so
 * a split the interface allows is never one the export refuses -- and below it
 * the two edges are the same edge the user has not finished dragging.
 */
const MIN_CUT_SEC = 0.05;

let counter = 0;

function nextId(): string {
  counter += 1;
  return `cut-${counter}`;
}

/** A file opens whole: one piece, the length of the file. */
export function wholeFile(durationSec: number): Cut[] {
  return [{ id: nextId(), startSec: 0, endSec: Math.max(durationSec, MIN_CUT_SEC) }];
}

/** Seconds that would be written, which is not the same as the span covered. */
export function keptLength(cuts: Cut[]): number {
  return cuts.reduce((total, cut) => total + Math.max(0, cut.endSec - cut.startSec), 0);
}

/** The piece that holds `seconds`, or null when the playhead is over a gap. */
export function cutAt(cuts: Cut[], seconds: number): Cut | null {
  return cuts.find((cut) => seconds >= cut.startSec && seconds <= cut.endSec) ?? null;
}

/**
 * Split whichever piece holds `seconds` into two.
 *
 * Refused at the very edges of a piece, where the second half would be shorter
 * than the floor: the user pressing the key at a boundary means "here", and the
 * honest answer is that there is nothing to divide rather than a sliver that
 * the export would then reject.
 */
export function splitAt(cuts: Cut[], seconds: number): Cut[] {
  const index = cuts.findIndex(
    (cut) => seconds > cut.startSec + MIN_CUT_SEC && seconds < cut.endSec - MIN_CUT_SEC,
  );
  if (index < 0) return cuts;

  const cut = cuts[index]!;
  const left: Cut = { id: nextId(), startSec: cut.startSec, endSec: seconds };
  const right: Cut = { id: nextId(), startSec: seconds, endSec: cut.endSec };
  return [...cuts.slice(0, index), left, right, ...cuts.slice(index + 1)];
}

/**
 * Drop one piece. The last one cannot go: an export of nothing is not a
 * shorter video, it is a file with no frames in it, and the interface disables
 * the control rather than letting the ask be made and then refused.
 */
export function removeCut(cuts: Cut[], id: string): Cut[] {
  if (cuts.length <= 1) return cuts;
  const next = cuts.filter((cut) => cut.id !== id);
  return next.length === cuts.length ? cuts : next;
}

/**
 * Move one edge, stopped by its neighbours rather than pushing them.
 *
 * A piece may be dragged into the gap its neighbour left behind but never
 * through the neighbour itself, which is what keeps the list sorted and
 * non-overlapping without ever having to sort it.
 */
export function moveEdge(
  cuts: Cut[],
  id: string,
  edge: 'start' | 'end',
  seconds: number,
  durationSec: number,
): Cut[] {
  const index = cuts.findIndex((cut) => cut.id === id);
  if (index < 0) return cuts;
  const cut = cuts[index]!;

  const low = edge === 'start' ? (cuts[index - 1]?.endSec ?? 0) : cut.startSec + MIN_CUT_SEC;
  const high =
    edge === 'start'
      ? cut.endSec - MIN_CUT_SEC
      : (cuts[index + 1]?.startSec ?? Math.max(durationSec, MIN_CUT_SEC));

  const placed = Math.min(Math.max(seconds, low), Math.max(low, high));
  const next = [...cuts];
  next[index] = edge === 'start' ? { ...cut, startSec: placed } : { ...cut, endSec: placed };
  return next;
}

/**
 * Where the playhead should go when it walks off the end of a kept piece.
 *
 * Playback skips the dropped pieces, because what the user is watching is the
 * film they are making rather than the one they started with.
 */
export function nextKeptPosition(cuts: Cut[], seconds: number): number | null {
  const inside = cutAt(cuts, seconds);
  if (inside) return seconds;
  const following = cuts.find((cut) => cut.startSec > seconds);
  return following ? following.startSec : null;
}

/**
 * Where a position in the source falls in the result: the kept seconds ahead
 * of it. A position in a dropped piece is where the next kept one begins, which
 * is where playback carries on from.
 */
export function outputPosition(cuts: Cut[], seconds: number): number {
  let total = 0;
  for (const cut of cuts) {
    if (seconds <= cut.startSec) return total;
    if (seconds < cut.endSec) return total + (seconds - cut.startSec);
    total += cut.endSec - cut.startSec;
  }
  return total;
}

/**
 * The stretches of the source an added sound plays under.
 *
 * The sound belongs to the result, not to the source: it starts with the first
 * kept frame and runs on through each kept piece in turn, across the joins,
 * until it runs out. A sound of unknown length is drawn under everything.
 */
export function soundSpans(cuts: Cut[], lengthSec: number | null): EditSegment[] {
  let left = lengthSec ?? Number.POSITIVE_INFINITY;
  const spans: EditSegment[] = [];
  for (const cut of cuts) {
    if (left <= 0) break;
    const covered = Math.min(cut.endSec - cut.startSec, left);
    spans.push({ startSec: cut.startSec, endSec: cut.startSec + covered });
    left -= covered;
  }
  return spans;
}

/** The export's own shape: identity is ours, not the backend's. */
export function toSegments(cuts: Cut[]): EditSegment[] {
  return cuts.map((cut) => ({ startSec: cut.startSec, endSec: cut.endSec }));
}
