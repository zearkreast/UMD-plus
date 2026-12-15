import { createContext, useContext } from 'react';

import { Segmented, type SegmentedOption } from './Segmented';

/**
 * Set by the desktop shell while it draws a group's switch itself, above the
 * screens (see App). A page's own copy then only keeps its place, so the
 * switch stays still while the screen under it changes and its thumb glides.
 */
export const TitleTabsHosted = createContext(false);

/**
 * Screens that share one entry in the desktop's navigation -- Edit with
 * Convert; Running, History and Subscriptions -- switched between by the same
 * pills as any other choice, in the page title's place.
 */
export function TitleTabs<T extends string>({
  value,
  options,
  onChange,
}: {
  value: T;
  options: SegmentedOption<T>[];
  onChange: (value: T) => void;
}) {
  const hosted = useContext(TitleTabsHosted);
  return (
    <span
      className={hosted ? 'invisible block text-[13px] font-normal tracking-normal' : 'block text-[13px] font-normal tracking-normal'}
      aria-hidden={hosted || undefined}
      inert={hosted || undefined}
    >
      <Segmented value={value} options={options} onChange={onChange} className="w-max min-w-[260px]" />
    </span>
  );
}
