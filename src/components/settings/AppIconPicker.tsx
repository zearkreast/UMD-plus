import { Check } from 'lucide-react';

import { Logo } from '@/components/layout/Logo';
import { Toggle } from '@/components/ui/Toggle';
import { useTranslation } from '@/i18n';
import type { TranslationKey } from '@/i18n';
import { cn } from '@/lib/cn';
import { triggerHaptic } from '@/lib/uiStyle';
import { ICON_TILES } from '@/theme/colours';
import type { AppIcon } from '@/types';

const ICONS: { id: AppIcon; label: TranslationKey }[] = [
  { id: 'default', label: 'settings.appIconDefault' },
  { id: 'blue', label: 'settings.appIconBlue' },
  { id: 'emerald', label: 'settings.appIconEmerald' },
  { id: 'violet', label: 'settings.appIconViolet' },
  { id: 'rose', label: 'settings.appIconRose' },
  { id: 'cyan', label: 'settings.appIconCyan' },
  { id: 'graphite', label: 'settings.appIconGraphite' },
];

interface AppIconPickerProps {
  value: AppIcon;
  black: boolean;
  onChange: (icon: AppIcon) => void;
  onBlackChange: (black: boolean) => void;
}

export function AppIconPicker({ value, black, onChange, onBlackChange }: AppIconPickerProps) {
  const { t } = useTranslation();
  const tile = black ? ICON_TILES.black : ICON_TILES.dark;

  const select = (next: AppIcon) => {
    if (next === value) return;
    triggerHaptic('confirm');
    onChange(next);
  };

  return (
    <div className="space-y-3.5">
      <div
        role="radiogroup"
        aria-label={t('settings.appIcon')}
        className="grid grid-cols-4 gap-2 sm:grid-cols-7"
      >
        {ICONS.map((option) => {
          const selected = option.id === value;
          return (
            <button
              key={option.id}
              type="button"
              role="radio"
              aria-checked={selected}
              onClick={() => select(option.id)}
              className={cn(
                'pressable flex cursor-pointer flex-col items-center gap-1.5 rounded-[16px] border px-1 py-2.5 text-center transition-colors duration-150',
                selected
                  ? 'border-accent bg-accent-soft/60'
                  : 'border-[var(--border)] bg-surface-sunken/60 hover:bg-surface-hover active:bg-surface-active',
              )}
            >
              <span
                className={cn(
                  'relative flex size-13 items-center justify-center rounded-[14px] shadow-soft',
                  black && 'ring-1 ring-white/15',
                )}
                style={{ backgroundColor: tile }}
              >
                <Logo size={30} variant={option.id} />
                {selected && (
                  <span className="absolute -right-1.5 -top-1.5 flex size-5 items-center justify-center rounded-full bg-accent text-accent-fg shadow-soft">
                    <Check size={12} strokeWidth={2.8} aria-hidden="true" />
                  </span>
                )}
              </span>
              <span className="w-full truncate text-[11.5px] font-medium text-fg">
                {t(option.label)}
              </span>
            </button>
          );
        })}
      </div>
      <div className="flex items-center justify-between gap-3">
        <div className="min-w-0">
          <div className="text-[13px] font-medium text-fg">{t('settings.appIconBlack')}</div>
          <div className="text-[12px] text-fg-muted">{t('settings.appIconBlackHint')}</div>
        </div>
        <Toggle checked={black} onChange={onBlackChange} label={t('settings.appIconBlack')} />
      </div>
    </div>
  );
}
