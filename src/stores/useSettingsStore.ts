import { getCurrentWindow, Theme } from '@tauri-apps/api/window';
import { MotionGlobalConfig } from 'motion/react';
import { create } from 'zustand';

import { detectSystemLanguage, setLanguage } from '@/i18n';
import { IS_MOBILE } from '@/lib/platform';
import { effectiveUiStyle, systemBarColor } from '@/lib/uiStyle';
import * as ipc from '@/services/ipc';
import type { Settings, ThemePreference, UiStyle } from '@/types';

interface SettingsState {
  settings: Settings | null;
  loading: boolean;
  saving: boolean;
  load: () => Promise<void>;
  /** Optimistic: the UI updates immediately, then reconciles with what Rust
   *  returns after sanitising (clamped numbers, normalised empty strings). */
  update: (patch: Partial<Settings>) => Promise<void>;
  reset: () => Promise<void>;
  applyExternal: (settings: Settings) => void;
}

function applySideEffects(settings: Settings) {
  setLanguage(settings.language);
  applyUiStyle(settings);
  applyTheme(settings.theme, settings);
  applyMotion(settings);
}

function applyUiStyle(settings: Settings) {
  const root = document.documentElement;
  const style = effectiveUiStyle(settings);
  root.dataset.uiStyle = style;
  root.dataset.brandAccent = IS_MOBILE && style !== 'standard' && settings.uiStyleBrandAccent ? 'true' : 'false';
  root.dataset.amoled = IS_MOBILE && settings.amoledDark ? 'true' : 'false';
}

/**
 * "Reduce motion" has two audiences. The stylesheet reads the data attributes
 * for CSS transitions and keyframes; Motion runs its animations in JavaScript
 * and never sees CSS, so it is told through its global config. That flag is
 * read as each animation starts, so the change applies from the next animation
 * on without remounting anything.
 *
 * Low resource mode promises fewer visual effects, and movement is most of
 * them, so it implies reduced motion without flipping the user's own toggle.
 */
function applyMotion(settings: Settings) {
  const reduce = settings.reduceMotion || settings.lowResourceMode;
  const root = document.documentElement;
  root.dataset.reduceMotion = reduce ? 'true' : 'false';
  root.dataset.lowResource = settings.lowResourceMode ? 'true' : 'false';
  MotionGlobalConfig.skipAnimations = reduce;
}

/**
 * The first launch after install speaks the system's language rather than the
 * stored default. Only the webview knows that language -- on a phone including
 * one chosen for this app alone -- so it is filled in here, before anything is
 * drawn. It is saved at once, which makes it a stored choice like any other:
 * no later launch looks at the system again, so nothing here can override
 * what the user picks in Settings, before onboarding is finished or after.
 */
async function seedLanguage(settings: Settings): Promise<Settings> {
  const seeded = { ...settings, language: detectSystemLanguage() };
  // Not saved, it still holds for this launch, and the next one asks again.
  return ipc.saveSettings(seeded).catch(() => seeded);
}

let systemThemeQuery: MediaQueryList | null = null;
let systemThemeListener: ((event: MediaQueryListEvent) => void) | null = null;

/**
 * Theme is a class on <html>. "System" installs a listener so the app follows
 * the OS while that option is selected, and removes it as soon as it is not --
 * an always-on listener would fight an explicit choice.
 */
export function applyTheme(preference: ThemePreference, settings?: Pick<Settings, 'uiStyle' | 'amoledDark'> | null) {
  const root = document.documentElement;

  if (systemThemeQuery && systemThemeListener) {
    systemThemeQuery.removeEventListener('change', systemThemeListener);
    systemThemeListener = null;
  }

  const style: UiStyle = effectiveUiStyle(settings);
  const amoled = IS_MOBILE && Boolean(settings?.amoledDark);

  const setClass = (dark: boolean) => {
    root.classList.toggle('dark', dark);
    root.style.colorScheme = dark ? 'dark' : 'light';
    if (IS_MOBILE) {
      void ipc.platformSetSystemBars(dark, systemBarColor(style, dark, amoled)).catch(() => {});
    }
  };

  // The native title bar is painted by Windows, not by this stylesheet, so it
  // has to be told separately. `null` hands the decision back to the OS, which
  // is exactly what "System" means.
  const nativeTheme: Theme | null =
    preference === 'system' ? null : preference === 'dark' ? 'dark' : 'light';
  void getCurrentWindow()
    .setTheme(nativeTheme)
    .catch(() => {
      // Not fatal: the window keeps whatever theme it had.
    });

  if (preference === 'system') {
    systemThemeQuery ??= window.matchMedia('(prefers-color-scheme: dark)');
    setClass(systemThemeQuery.matches);
    systemThemeListener = (event) => setClass(event.matches);
    systemThemeQuery.addEventListener('change', systemThemeListener);
    return;
  }

  setClass(preference === 'dark');
}

export const useSettingsStore = create<SettingsState>((set, get) => ({
  settings: null,
  loading: true,
  saving: false,

  load: async () => {
    set({ loading: true });
    try {
      const [loaded, firstLaunch] = await Promise.all([
        ipc.getSettings(),
        ipc.isFirstLaunch().catch(() => false),
      ]);
      const settings = firstLaunch ? await seedLanguage(loaded) : loaded;
      applySideEffects(settings);
      set({ settings, loading: false });
    } catch {
      set({ loading: false });
    }
  },

  update: async (patch) => {
    const current = get().settings;
    if (!current) return;

    const optimistic = { ...current, ...patch };
    applySideEffects(optimistic);
    set({ settings: optimistic, saving: true });

    try {
      const saved = await ipc.saveSettings(optimistic);
      applySideEffects(saved);
      set({ settings: saved, saving: false });
    } catch {
      // Put the previous values back rather than leaving the UI showing a
      // setting that was never persisted.
      applySideEffects(current);
      set({ settings: current, saving: false });
    }
  },

  reset: async () => {
    set({ saving: true });
    // Back to what a first launch starts from, which speaks the system's
    // language: the stored default is only English for want of knowing it.
    // Handed to the reset rather than saved after it, which would show the
    // app in English for the moment between the two.
    const settings = await ipc.resetSettings(detectSystemLanguage());
    applySideEffects(settings);
    set({ settings, saving: false });
  },

  applyExternal: (settings) => {
    applySideEffects(settings);
    set({ settings });
  },
}));

/** Settings are loaded before first paint, so components can rely on them. */
export function useSettings(): Settings | null {
  return useSettingsStore((state) => state.settings);
}
