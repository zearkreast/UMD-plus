import { Segmented } from './Segmented';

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
  options: { value: T; label: string }[];
  onChange: (value: T) => void;
}) {
  return (
    <span className="block text-[13px] font-normal tracking-normal">
      <Segmented value={value} options={options} onChange={onChange} className="w-max min-w-[260px]" />
    </span>
  );
}
