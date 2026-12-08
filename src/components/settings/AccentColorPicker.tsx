import { Check } from 'lucide-react';

import { useTranslation } from '@/i18n';
import type { TranslationKey } from '@/i18n';
import { cn } from '@/lib/cn';
import { triggerHaptic } from '@/lib/uiStyle';
import type { AccentColor } from '@/types';

interface AccentOption {
  id: AccentColor;
  label: TranslationKey;
  swatch: string;
  ink: string;
}

const ACCENTS: AccentOption[] = [
  { id: 'orange', label: 'settings.accentOrange', swatch: '#FF8A4C', ink: '#1D0E05' },
  { id: 'blue', label: 'settings.accentBlue', swatch: '#0D84FF', ink: '#FFFFFF' },
  { id: 'emerald', label: 'settings.accentEmerald', swatch: '#30D158', ink: '#051D14' },
  { id: 'violet', label: 'settings.accentViolet', swatch: '#8B5CF6', ink: '#FFFFFF' },
  { id: 'rose', label: 'settings.accentRose', swatch: '#F43F5E', ink: '#FFFFFF' },
  { id: 'cyan', label: 'settings.accentCyan', swatch: '#06B6D4', ink: '#051D24' },
];

interface AccentColorPickerProps {
  value: AccentColor;
  onChange: (accent: AccentColor) => void;
}

export function AccentColorPicker({ value, onChange }: AccentColorPickerProps) {
  const { t } = useTranslation();

  const select = (next: AccentColor) => {
    if (next === value) return;
    triggerHaptic('tick');
    onChange(next);
  };

  return (
    <div
      role="radiogroup"
      aria-label={t('settings.accentColor')}
      className="grid grid-cols-6 gap-2 sm:flex sm:flex-wrap sm:gap-2.5"
    >
      {ACCENTS.map((option) => {
        const selected = option.id === value;
        return (
          <button
            key={option.id}
            type="button"
            role="radio"
            aria-checked={selected}
            aria-label={t(option.label)}
            title={t(option.label)}
            onClick={() => select(option.id)}
            className={cn(
              'pressable-sm flex size-11 cursor-pointer items-center justify-center rounded-full border-2 transition-transform',
              selected ? 'border-fg scale-[1.04]' : 'border-transparent hover:scale-[1.04]',
            )}
            style={{ backgroundColor: option.swatch, color: option.ink }}
          >
            {selected && <Check size={18} strokeWidth={2.6} aria-hidden="true" />}
          </button>
        );
      })}
    </div>
  );
}
