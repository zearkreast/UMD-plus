import { Check } from 'lucide-react';

import { useTranslation } from '@/i18n';
import type { TranslationKey } from '@/i18n';
import { cn } from '@/lib/cn';
import { triggerHaptic } from '@/lib/uiStyle';
import { ACCENTS as COLOURS } from '@/theme/colours';
import type { AccentColor } from '@/types';

const ACCENTS: { id: AccentColor; label: TranslationKey }[] = [
  { id: 'orange', label: 'settings.accentOrange' },
  { id: 'blue', label: 'settings.accentBlue' },
  { id: 'emerald', label: 'settings.accentEmerald' },
  { id: 'violet', label: 'settings.accentViolet' },
  { id: 'rose', label: 'settings.accentRose' },
  { id: 'cyan', label: 'settings.accentCyan' },
  { id: 'gray', label: 'settings.accentGray' },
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
      className="grid grid-cols-7 justify-items-center gap-1.5 sm:flex sm:flex-wrap sm:gap-2.5"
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
              'pressable-sm flex size-10 cursor-pointer sm:size-11 items-center justify-center rounded-full border-2 transition-transform',
              selected ? 'border-fg scale-[1.04]' : 'border-transparent hover:scale-[1.04]',
            )}
            style={{ backgroundColor: COLOURS[option.id].accent, color: COLOURS[option.id].ink }}
          >
            {selected && <Check size={18} strokeWidth={2.6} aria-hidden="true" />}
          </button>
        );
      })}
    </div>
  );
}
