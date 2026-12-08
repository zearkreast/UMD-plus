import type { AccentColor, AppIcon } from '@/types';

import table from './colours.json';

/**
 * The accent and icon colours, in one place. An accent's `accent` is the
 * dark theme's `--accent`, the picker's swatch and Android's notification tint
 * (`AccentColor::hex` in settings.rs); its `mark` is the in-app mark
 * (Logo.tsx) and the glow behind it (`--brand-ember`, `--brand-amber`). The
 * icon gradients are the launcher icons (scripts/generate/launcher-icons.mjs)
 * and their previews in the picker. Tests in settings.rs hold globals.css and
 * the notification tints to this file.
 */
export interface AccentColours {
  accent: string;
  ink: string;
  mark: readonly [string, string];
}

export const ACCENTS = table.accents as unknown as Record<AccentColor, AccentColours>;
export const ICON_MARKS = table.icons as unknown as Record<AppIcon, readonly [string, string]>;
export const ICON_TILES = table.tiles;
