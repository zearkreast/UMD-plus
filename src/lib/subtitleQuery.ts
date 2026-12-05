import type { SubtitleQuery } from '@/types';

/**
 * A first guess at what a video's subtitles are filed under, from its title:
 * the name, the year in brackets, and a season and episode written as `S01E05`
 * or `1x05`. Everything after those, the release's own words, is left out.
 */
export function guessSubtitleQuery(title: string, language: string): SubtitleQuery {
  let name = title;
  let season: number | null = null;
  let episode: number | null = null;
  let year: number | null = null;

  const marked = /\b(?:s(\d{1,2})\s*e(\d{1,3})|(\d{1,2})x(\d{2,3}))\b/i.exec(name);
  if (marked) {
    season = Number(marked[1] ?? marked[3]);
    episode = Number(marked[2] ?? marked[4]);
    name = name.slice(0, marked.index);
  }

  const dated = /[([]?\b((?:19|20)\d{2})\b[)\]]?/.exec(name);
  if (dated && dated.index > 0) {
    year = Number(dated[1]);
    name = name.slice(0, dated.index);
  }

  name = name
    .replace(/[._]+/g, ' ')
    .replace(/\s+[-–|:]+\s*$/, '')
    .replace(/\s+/g, ' ')
    .trim();

  return { query: name || title.trim(), year, season, episode, language };
}
