import type { AccentColor, AppIcon } from '@/types';

import table from './colours.json';

/**
 * The accent and icon colours, in one place. The dark-theme accent here is
 * what globals.css gives `--accent` in the dark theme, what the picker shows
 * and what Android tints notifications with (`AccentColor::hex` in
 * settings.rs); the icon gradients are the mark in the app (Logo.tsx) and on
 * the launcher (scripts/generate/launcher-icons.mjs). The tests in settings.rs
 * hold globals.css and the notification tints to this file.
 */
export interface AccentColours {
  accent: string;
  ink: string;
  mark: readonly [string, string];
}

export const ACCENTS = table.accents as unknown as Record<AccentColor, AccentColours>;
export const ICON_MARKS = table.icons as unknown as Record<AppIcon, readonly [string, string]>;
export const ICON_TILES = table.tiles;
