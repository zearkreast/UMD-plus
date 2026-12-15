import { motion } from 'motion/react';
import { useId } from 'react';

import type { IconComponent } from './icons';
import { cn } from '@/lib/cn';
import { SPRING } from '@/lib/motion';
import { IS_MOBILE } from '@/lib/platform';
import { triggerHaptic } from '@/lib/uiStyle';

export interface SegmentedOption<T extends string> {
  value: T;
  label: string;
  icon?: IconComponent;
  disabled?: boolean;
}

interface SegmentedProps<T extends string> {
  value: T;
  options: SegmentedOption<T>[];
  onChange: (value: T) => void;
  label?: string;
  size?: 'sm' | 'md';
  className?: string;
  /**
   * Names the thumb across two copies of the control, so that when one
   * screen hands over to another that carries the same switch the thumb
   * glides from the old choice to the new instead of appearing there.
   */
  thumbId?: string;
}

/**
 * Segmented control with a shared layout indicator: the highlight is a single
 * element that animates between segments instead of each segment fading, which
 * reads as one object moving rather than two crossfading.
 */
export function Segmented<T extends string>({
  value,
  options,
  onChange,
  label,
  size = 'md',
  className,
  thumbId,
}: SegmentedProps<T>) {
  const ownId = useId();
  const layoutId = thumbId ?? ownId;

  const stacked = IS_MOBILE && options.length >= 3 && options.every((option) => option.icon);

  return (
    <div className={cn('flex min-w-0 flex-col gap-1.5', className)}>
      {label && <span className="text-[12.5px] font-medium text-fg-muted">{label}</span>}
      <div
        role="radiogroup"
        aria-label={label}
        // The thumb's corner plus the 2px around it is the track's corner, so
        // the two curves share a centre whatever corner a style gives controls.
        className="segmented flex w-full min-w-0 items-stretch rounded-[var(--radius-control)] bg-fill p-0.5"
      >
        {options.map((option) => {
          const selected = option.value === value;
          const Icon = option.icon;
          return (
            <button
              key={option.value}
              type="button"
              role="radio"
              aria-checked={selected}
              disabled={option.disabled}
              onClick={() => {
                if (!selected) triggerHaptic('tick');
                onChange(option.value);
              }}
              className={cn(
                'segmented-option relative flex min-w-0 flex-auto cursor-pointer items-center justify-center gap-1.5 rounded-[calc(var(--radius-control)-2px)] font-medium',
                'transition-colors duration-150 ease-out-quint',
                'disabled:pointer-events-none disabled:opacity-40',
                IS_MOBILE
                  ? size === 'sm'
                    ? 'min-h-[44px] px-1.5 py-1.5 text-center text-[12.5px] leading-tight'
                    : 'min-h-[44px] px-2 py-1.5 text-center text-[14px] leading-tight'
                  : size === 'sm'
                    ? 'h-7 whitespace-nowrap px-2 text-[12.5px]'
                    : 'h-8 whitespace-nowrap px-3 text-[13px]',
                selected ? 'text-accent' : 'text-fg-muted hover:text-fg',
              )}
            >
              {selected && (
                <motion.span
                  layoutId={layoutId}
                  transition={SPRING.glide}
                  // The accent's own soft tint over the raised surface, as the
                  // phone's tab bar marks the screen that is showing.
                  className={cn(
                    'segmented-thumb absolute inset-0 rounded-[calc(var(--radius-control)-2px)] bg-surface',
                    'shadow-[0_1px_2px_rgb(40_20_10/0.1),0_2px_8px_-2px_rgb(40_20_10/0.1)]',
                    'dark:bg-surface-active dark:shadow-[inset_0_1px_0_rgb(255_240_228/0.06),0_1px_3px_rgb(0_0_0/0.45)]',
                    'bg-[image:linear-gradient(var(--accent-soft),var(--accent-soft))]',
                  )}
                />
              )}
              <span
                className={cn(
                  'relative z-10 flex min-w-0 items-center justify-center',
                  stacked ? 'flex-col gap-1 min-[440px]:flex-row min-[440px]:gap-1.5' : 'gap-1.5',
                )}
              >
                {Icon && <Icon size={IS_MOBILE ? 17 : 15} className="shrink-0" />}
                <span className={IS_MOBILE ? 'min-w-0 break-words' : 'truncate'}>
                  {option.label}
                </span>
              </span>
            </button>
          );
        })}
      </div>
    </div>
  );
}
