import { Check } from 'lucide-react';

import { Logo } from '@/components/layout/Logo';
import { useTranslation } from '@/i18n';
import type { TranslationKey } from '@/i18n';
import { cn } from '@/lib/cn';
import { triggerHaptic } from '@/lib/uiStyle';
import type { AppIcon } from '@/types';

interface IconOption {
  id: AppIcon;
  label: TranslationKey;
  tileBg: string;
  monochrome: boolean;
  ringBorder?: boolean;
}

const ICONS: IconOption[] = [
  { id: 'default', label: 'settings.appIconDefault', tileBg: '#1D1B23', monochrome: false },
  { id: 'amoled', label: 'settings.appIconAmoled', tileBg: '#000000', monochrome: true, ringBorder: true },
  { id: 'blue', label: 'settings.appIconBlue', tileBg: '#0D84FF', monochrome: true },
  { id: 'emerald', label: 'settings.appIconEmerald', tileBg: '#1FA855', monochrome: true },
  { id: 'violet', label: 'settings.appIconViolet', tileBg: '#7C3AED', monochrome: true },
  { id: 'graphite', label: 'settings.appIconGraphite', tileBg: '#27272A', monochrome: true },
];

interface AppIconPickerProps {
  value: AppIcon;
  onChange: (icon: AppIcon) => void;
}

export function AppIconPicker({ value, onChange }: AppIconPickerProps) {
  const { t } = useTranslation();

  const select = (next: AppIcon) => {
    if (next === value) return;
    triggerHaptic('confirm');
    onChange(next);
  };

  return (
    <div
      role="radiogroup"
      aria-label={t('settings.appIcon')}
      className="grid grid-cols-3 gap-2.5 sm:grid-cols-6"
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
              'pressable flex cursor-pointer flex-col items-center gap-2 rounded-[16px] border p-2.5 text-center transition-colors duration-150',
              selected
                ? 'border-accent bg-accent-soft/60'
                : 'border-[var(--border)] bg-surface-sunken/60 hover:bg-surface-hover active:bg-surface-active',
            )}
          >
            <span
              className={cn(
                'relative flex size-13 items-center justify-center rounded-[14px] shadow-soft',
                option.ringBorder && 'ring-1 ring-white/15',
              )}
              style={{ backgroundColor: option.tileBg }}
            >
              <Logo size={34} variant={option.id} monochrome={option.monochrome} />
              {selected && (
                <span className="absolute -right-1.5 -top-1.5 flex size-5 items-center justify-center rounded-full bg-accent text-accent-fg shadow-soft">
                  <Check size={12} strokeWidth={2.8} aria-hidden="true" />
                </span>
              )}
            </span>
            <span className="truncate text-[12px] font-medium text-fg">
              {t(option.label)}
            </span>
          </button>
        );
      })}
    </div>
  );
}
