import { IS_MOBILE } from '@/lib/platform';
import * as ipc from '@/services/ipc';
import type { Settings, UiStyle } from '@/types';

export function effectiveUiStyle(settings?: Pick<Settings, 'uiStyle'> | null): UiStyle {
  if (!IS_MOBILE) return 'standard';
  return settings?.uiStyle ?? 'standard';
}

export function systemBarColor(style: UiStyle, dark: boolean, amoled: boolean): string {
  if (dark && amoled) return '#000000';
  if (style === 'hyperOs') return dark ? '#0D0F14' : '#F4F6FA';
  if (style === 'oneUi') return dark ? '#010102' : '#F2F2F5';
  return dark ? '#141211' : '#F7F5F2';
}

export function triggerHaptic(kind: 'tick' | 'click' | 'confirm' = 'tick') {
  if (!IS_MOBILE) return;
  const root = document.documentElement;
  if (root.dataset.reduceMotion === 'true') return;
  if (root.dataset.uiStyle !== 'hyperOs') return;
  void ipc.platformHaptic(kind).catch(() => {});
}
