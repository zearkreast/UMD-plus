import { describe, expect, it } from 'vitest';

import { guessSubtitleQuery } from './subtitleQuery';

describe('guessSubtitleQuery', () => {
  it('reads a season and episode and leaves the release out', () => {
    expect(guessSubtitleQuery('Breaking.Bad.S01E05.720p.BluRay', 'tr')).toEqual({
      query: 'Breaking Bad',
      year: null,
      season: 1,
      episode: 5,
      language: 'tr',
    });
    expect(guessSubtitleQuery('The Office 2x03 - The Fight', 'en')).toMatchObject({
      query: 'The Office',
      season: 2,
      episode: 3,
    });
  });

  it('reads a year in brackets', () => {
    expect(guessSubtitleQuery('Inception (2010) 1080p', 'tr')).toMatchObject({ query: 'Inception', year: 2010 });
  });

  it('keeps a title that is a year, and one with nothing to read', () => {
    expect(guessSubtitleQuery('1917', 'tr')).toMatchObject({ query: '1917', year: null });
    expect(guessSubtitleQuery('My trip to Rome', 'tr')).toMatchObject({ query: 'My trip to Rome', season: null });
  });
});
