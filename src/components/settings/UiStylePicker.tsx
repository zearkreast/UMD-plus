import { Check, Sparkles, X } from 'lucide-react';
import { useEffect, useState } from 'react';

import { Button } from '@/components/ui/Button';
import { useTranslation } from '@/i18n';
import type { TranslationKey } from '@/i18n';
import { cn } from '@/lib/cn';
import { triggerHaptic } from '@/lib/uiStyle';
import * as ipc from '@/services/ipc';
import type { DeviceUiHint, UiStyle } from '@/types';

const HINT_DISMISSED_KEY = 'ud.uiStyleHint.dismissed';

interface StyleOption {
  id: UiStyle;
  label: TranslationKey;
  summary: TranslationKey;
}

const OPTIONS: StyleOption[] = [
  { id: 'standard', label: 'settings.uiStyleStandard', summary: 'settings.uiStyleStandardHint' },
  { id: 'hyperOs', label: 'settings.uiStyleHyperOs', summary: 'settings.uiStyleHyperOsHint' },
  { id: 'oneUi', label: 'settings.uiStyleOneUi', summary: 'settings.uiStyleOneUiHint' },
];

interface UiStylePickerProps {
  value: UiStyle;
  brandAccent: boolean;
  onChange: (style: UiStyle) => void;
}

export function UiStylePicker({ value, brandAccent, onChange }: UiStylePickerProps) {
  const { t } = useTranslation();
  const [hint, setHint] = useState<DeviceUiHint | null>(null);
  const [dismissed, setDismissed] = useState(
    () => localStorage.getItem(HINT_DISMISSED_KEY) === '1',
  );

  useEffect(() => {
    let alive = true;
    void ipc
      .platformDeviceUiHint()
      .then((result) => {
        if (alive && result) setHint(result);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, []);

  const showBanner = Boolean(
    hint?.recommended && value === 'standard' && !dismissed,
  );
  const activeOption = OPTIONS.find((option) => option.id === value) ?? OPTIONS[0]!;

  const select = (next: UiStyle) => {
    if (next === value) return;
    if (next === 'hyperOs') {
      void ipc.platformHaptic('confirm').catch(() => {});
    } else {
      triggerHaptic('tick');
    }
    onChange(next);
  };

  return (
    <div className="space-y-3">
      {showBanner && hint?.recommended && (
        <div className="flex items-center gap-3 rounded-[var(--radius-control)] border border-[var(--border)] bg-accent-soft px-3.5 py-2.5">
          <Sparkles size={16} className="shrink-0 text-accent" />
          <div className="min-w-0 flex-1">
            <p className="text-[13px] font-medium text-fg">
              {t('settings.uiStyleDetected', { os: hint.osName ?? 'Android' })}
            </p>
            <p className="text-[12px] text-fg-muted">
              {hint.recommended === 'hyperOs'
                ? t('settings.uiStyleDetectedHyperOs')
                : t('settings.uiStyleDetectedOneUi')}
            </p>
          </div>
          <Button
            size="sm"
            variant="primary"
            onClick={() => {
              select(hint.recommended!);
              localStorage.setItem(HINT_DISMISSED_KEY, '1');
              setDismissed(true);
            }}
          >
            {t('settings.uiStyleApply')}
          </Button>
          <button
            type="button"
            aria-label={t('common.close')}
            onClick={() => {
              localStorage.setItem(HINT_DISMISSED_KEY, '1');
              setDismissed(true);
            }}
            className="pressable-sm flex size-7 shrink-0 items-center justify-center rounded-full text-fg-muted hover:text-fg"
          >
            <X size={15} />
          </button>
        </div>
      )}

      <div
        role="radiogroup"
        aria-label={t('settings.uiStyle')}
        className="grid grid-cols-3 gap-2.5"
      >
        {OPTIONS.map((option) => {
          const selected = option.id === value;
          return (
            <button
              key={option.id}
              type="button"
              role="radio"
              aria-checked={selected}
              onClick={() => select(option.id)}
              className={cn(
                'pressable flex flex-col items-center gap-2 rounded-[16px] border p-2 text-center transition-colors duration-150',
                selected
                  ? 'border-accent bg-accent-soft/70'
                  : 'border-[var(--border)] bg-surface-sunken/60 active:bg-surface-active',
              )}
            >
              <StylePreview style={option.id} brandAccent={brandAccent} />
              <span className="flex items-center gap-1 text-[12.5px] font-semibold text-fg">
                {selected && <Check size={13} className="text-accent" />}
                {t(option.label)}
              </span>
            </button>
          );
        })}
      </div>

      <p className="text-[12.5px] leading-relaxed text-fg-muted">
        {t(activeOption.summary)}
      </p>
    </div>
  );
}

function StylePreview({ style, brandAccent }: { style: UiStyle; brandAccent: boolean }) {
  const accentBg =
    style === 'standard' || brandAccent
      ? 'bg-[#ff7a3d]'
      : style === 'hyperOs'
        ? 'bg-[#2b9bff]'
        : 'bg-[#0381fe]';

  if (style === 'hyperOs') {
    return (
      <div className="flex h-[74px] w-full flex-col justify-between overflow-hidden rounded-[12px] border border-[var(--border)] bg-[#0f131b] p-1.5">
        <div className="flex items-center justify-between px-1">
          <span className="h-1.5 w-8 rounded-full bg-white/75" />
          <span className="size-1.5 rounded-full bg-white/40" />
        </div>
        <div className="space-y-1">
          <div className="h-4 rounded-[7px] bg-[#1e2433] px-1.5 py-1">
            <span className={cn('block h-1.5 w-6 rounded-full', accentBg)} />
          </div>
          <div className="h-3 rounded-[7px] bg-[#1e2433]/80" />
        </div>
        <div className="mx-1 flex h-3.5 items-center justify-around rounded-full border border-white/15 bg-white/12 px-1.5">
          <span className={cn('h-1.5 w-3.5 rounded-full', accentBg)} />
          <span className="size-1.5 rounded-full bg-white/45" />
          <span className="size-1.5 rounded-full bg-white/45" />
        </div>
      </div>
    );
  }

  if (style === 'oneUi') {
    return (
      <div className="flex h-[74px] w-full flex-col justify-between overflow-hidden rounded-[12px] border border-[var(--border)] bg-[#050507] pt-2">
        <div className="px-2">
          <span className="block h-2.5 w-11 rounded-full bg-white/85" />
        </div>
        <div className="mx-1.5 rounded-[9px] bg-[#1a1a1f] p-1.5">
          <span className={cn('block h-1.5 w-7 rounded-full', accentBg)} />
          <span className="mt-1 block h-1 w-9 rounded-full bg-white/30" />
        </div>
        <div className="flex h-3.5 items-center justify-around border-t border-white/10 bg-[#050507] px-2">
          <span className={cn('h-[2px] w-3.5 rounded-full', accentBg)} />
          <span className="size-1.5 rounded-full bg-white/40" />
          <span className="size-1.5 rounded-full bg-white/40" />
        </div>
      </div>
    );
  }

  return (
    <div className="flex h-[74px] w-full flex-col justify-between overflow-hidden rounded-[12px] border border-[var(--border)] bg-[#141211] pt-1.5">
      <div className="px-2">
        <span className="block h-1.5 w-9 rounded-full bg-[#f6f2ee]/80" />
      </div>
      <div className="mx-1.5 space-y-1">
        <div className="h-4 rounded-[6px] border border-white/10 bg-[#211e1c] px-1.5 py-1">
          <span className={cn('block h-1.5 w-6 rounded-full', accentBg)} />
        </div>
        <div className="h-3 rounded-[6px] border border-white/10 bg-[#211e1c]/80" />
      </div>
      <div className="flex h-3.5 items-center justify-around border-t border-white/10 bg-[#141211] px-2">
        <span className={cn('h-1.5 w-3.5 rounded-full', accentBg)} />
        <span className="size-1.5 rounded-full bg-[#b9b1ab]/50" />
        <span className="size-1.5 rounded-full bg-[#b9b1ab]/50" />
      </div>
    </div>
  );
}
