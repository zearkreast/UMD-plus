import { ChevronLeft, Info } from '@/components/ui/icons';
import { IconButton } from '@/components/ui/IconButton';
import { useTranslation } from '@/i18n';
import type { TranslationKey } from '@/i18n';
import { cn } from '@/lib/cn';
import type { UiStyle } from '@/types';
import { Wordmark } from './Logo';
import type { Route } from './Sidebar';

export const ROUTE_TITLES: Record<Route, TranslationKey> = {
  home: 'app.name',
  // Both halves of it on a phone, the history included.
  downloads: 'downloads.title',
  convert: 'convert.title',
  editor: 'editor.title',
  history: 'history.title',
  subscriptions: 'subs.title',
  settings: 'settings.title',
  about: 'nav.about',
};

interface TopbarProps {
  route: Route;
  onOpenAbout: () => void;
  onBack: () => void;
  uiStyle?: UiStyle;
}

export function Topbar({ route, onOpenAbout, onBack, uiStyle = 'standard' }: TopbarProps) {
  const { t } = useTranslation();
  const over = route === 'about';
  const isHyper = uiStyle === 'hyperOs';
  const oneUiExpanded = uiStyle === 'oneUi' && route !== 'home' && !over;

  return (
    <header
      className={cn(
        'relative z-20 flex h-12 shrink-0 items-center',
        over ? 'gap-1 px-1.5' : 'gap-3 pl-4 pr-2',
        isHyper && route !== 'home' && 'hyper-glass-bar',
      )}
    >
      {over && (
        <button
          type="button"
          onClick={onBack}
          aria-label={t('common.back')}
          className="pressable-sm flex size-11 shrink-0 items-center justify-center rounded-full text-fg active:bg-surface-active"
        >
          <ChevronLeft size={24} />
        </button>
      )}

      <h1 className="min-w-0 flex-1 truncate text-[17px] font-semibold tracking-[-0.01em] text-fg">
        {route === 'home' ? (
          <Wordmark name={t('app.name')} className="font-bold tracking-[-0.02em]" />
        ) : oneUiExpanded ? null : (
          t(ROUTE_TITLES[route])
        )}
      </h1>

      {!over && (
        <IconButton icon={<Info size={19} />} label={t('nav.about')} onClick={onOpenAbout} />
      )}
    </header>
  );
}
