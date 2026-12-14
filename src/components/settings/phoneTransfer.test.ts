import { describe, expect, test } from 'vitest';

import type { BridgeStatus } from '@/types';
import { countdown, sendableSites, siteName, transferLinkIn } from './phoneTransfer';

function status(patch: Partial<BridgeStatus> = {}): BridgeStatus {
  return {
    supported: true,
    storeListed: true,
    enabled: true,
    registered: true,
    connected: true,
    browser: 'Chrome',
    profileLabel: null,
    accountHint: null,
    extensionVersion: null,
    lastPushAt: null,
    session: 'none',
    tiktokSession: 'none',
    tiktokLastPushAt: null,
    redditSession: 'none',
    xSession: 'none',
    threadsSession: 'none',
    otherSession: 'none',
    otherDomain: null,
    hostPath: null,
    appVersion: '0.0.0',
    extensionId: 'x',
    ...patch,
  };
}

describe('sendableSites', () => {
  test('offers nothing when no session is fresh', () => {
    expect(sendableSites(status({ session: 'stale', tiktokSession: 'stale' }))).toEqual([]);
  });

  test('offers every fresh session, the other site only with its domain', () => {
    expect(
      sendableSites(
        status({
          session: 'fresh',
          tiktokSession: 'stale',
          xSession: 'fresh',
          otherSession: 'fresh',
          otherDomain: 'instagram.com',
        }),
      ),
    ).toEqual(['youtube', 'x', 'other']);
    expect(sendableSites(status({ otherSession: 'fresh', otherDomain: null }))).toEqual([]);
  });
});

describe('siteName', () => {
  test('names the other-site slot by its domain', () => {
    expect(siteName('other', status({ otherDomain: 'instagram.com' }))).toBe('instagram.com');
    expect(siteName('tiktok', null)).toBe('TikTok');
  });
});

describe('countdown', () => {
  test('reads minutes and seconds, and stops at zero', () => {
    expect(countdown(1_000_120, 1_000_000_000)).toBe('2:00');
    expect(countdown(1_000_065, 1_000_000_500)).toBe('1:05');
    expect(countdown(1_000_000, 1_000_009_000)).toBe('0:00');
  });
});

describe('transferLinkIn', () => {
  const code = 'umdplus://transfer?v=1&a=192.168.1.20,10.0.0.4&p=40123&t=abc&k=def&e=1763000000';

  test('finds the code opened from the camera, or inside shared text', () => {
    expect(transferLinkIn(code)).toEqual({ code, addresses: ['192.168.1.20', '10.0.0.4'] });
    expect(transferLinkIn(`Kod: ${code} `)?.code).toBe(code);
  });

  test('leaves every other text alone', () => {
    expect(transferLinkIn('https://www.instagram.com/gezgin.ada/')).toBeNull();
    expect(transferLinkIn('umdplus://other?a=1')).toBeNull();
  });
});
