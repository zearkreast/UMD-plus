import { describe, expect, test, vi } from 'vitest';

const platform = vi.hoisted(() => ({ IS_MOBILE: true }));
vi.mock('@/lib/platform', () => platform);
vi.mock('@/services/ipc', () => ({ platformHaptic: vi.fn(async () => {}) }));

const { effectiveUiStyle, systemBarColor } = await import('@/lib/uiStyle');

describe('effectiveUiStyle', () => {
  test('always returns standard on desktop', () => {
    platform.IS_MOBILE = false;
    expect(effectiveUiStyle({ uiStyle: 'hyperOs' })).toBe('standard');
    expect(effectiveUiStyle({ uiStyle: 'oneUi' })).toBe('standard');
  });

  test('returns selected style on mobile and defaults to standard', () => {
    platform.IS_MOBILE = true;
    expect(effectiveUiStyle(undefined)).toBe('standard');
    expect(effectiveUiStyle(null)).toBe('standard');
    expect(effectiveUiStyle({ uiStyle: 'hyperOs' })).toBe('hyperOs');
    expect(effectiveUiStyle({ uiStyle: 'oneUi' })).toBe('oneUi');
  });
});

describe('systemBarColor', () => {
  test('returns pure black when dark and AMOLED are both on', () => {
    expect(systemBarColor('standard', true, true)).toBe('#000000');
    expect(systemBarColor('hyperOs', true, true)).toBe('#000000');
    expect(systemBarColor('oneUi', true, true)).toBe('#000000');
  });

  test('ignores AMOLED in light theme and matches style background', () => {
    expect(systemBarColor('standard', false, true)).toBe('#F7F5F2');
    expect(systemBarColor('hyperOs', false, true)).toBe('#F4F6FA');
    expect(systemBarColor('oneUi', false, true)).toBe('#F2F2F5');
  });

  test('matches dark surface per style when AMOLED is off', () => {
    expect(systemBarColor('standard', true, false)).toBe('#141211');
    expect(systemBarColor('hyperOs', true, false)).toBe('#0D0F14');
    expect(systemBarColor('oneUi', true, false)).toBe('#010102');
  });
});
