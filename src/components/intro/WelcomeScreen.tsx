import { open } from '@tauri-apps/plugin-dialog';
import { AnimatePresence, motion } from 'motion/react';
import { useCallback, useEffect, useState } from 'react';

import {
  Check,
  ChevronLeft,
  ChevronRight,
  Download,
  Folder,
  FolderOpen,
  Link,
  Moon,
  Palette,
  Sliders,
  Sparkles,
  Sun,
  SystemTheme,
  Wrench,
} from '@/components/ui/icons';
import { Logo } from '@/components/layout/Logo';
import { AccentColorPicker } from '@/components/settings/AccentColorPicker';
import { BrowserLinkCard, useBridgeStatus } from '@/components/settings/BrowserLinkCard';
import { PhoneSessionsCard } from '@/components/settings/PhoneSessionsCard';
import { ToolCard } from '@/components/settings/ToolCard';
import { UiStylePicker } from '@/components/settings/UiStylePicker';
import { Button } from '@/components/ui/Button';
import { Dropdown } from '@/components/ui/Dropdown';
import { Segmented } from '@/components/ui/Segmented';
import { SettingGroup, SettingRow, ToggleRow } from '@/components/ui/SettingRow';
import { TextInput } from '@/components/ui/TextInput';
import { Tooltip } from '@/components/ui/Tooltip';
import { useBackLayer } from '@/hooks/useBackLayer';
import { LANGUAGES, useTranslation } from '@/i18n';
import type { TranslationKey } from '@/i18n';
import { cn } from '@/lib/cn';
import { truncateMiddle } from '@/lib/format';
import { T } from '@/lib/motion';
import { IS_MOBILE } from '@/lib/platform';
import { useSettingsStore } from '@/stores/useSettingsStore';
import { useToolsStore } from '@/stores/useToolsStore';
import type { LanguageCode, LyricsMode, Settings, ThemePreference, ToolKind } from '@/types';

type StepId = 'welcome' | 'tools' | 'connector' | 'features' | 'ready';

const STEPS: readonly { id: StepId; label: TranslationKey; icon: typeof Sparkles }[] = [
  { id: 'welcome', label: 'onboarding.stepLook', icon: Palette },
  { id: 'tools', label: 'onboarding.stepTools', icon: Wrench },
  { id: 'connector', label: 'onboarding.stepConnector', icon: Link },
  { id: 'features', label: 'onboarding.stepFeatures', icon: Sliders },
  { id: 'ready', label: 'onboarding.stepReady', icon: Sparkles },
];

interface WelcomeScreenProps {
  settings: Settings;
  onStart: () => void;
  /** Opened again from About rather than on a first launch. */
  replay?: boolean;
  /** Shown once to an existing install upgrading from an older version. */
  upgrading?: boolean;
}

/** Interactive setup wizard covering look, tools, connector, and discoverable features. */
export function WelcomeScreen({
  settings,
  onStart,
  replay = false,
  upgrading = false,
}: WelcomeScreenProps) {
  const { t } = useTranslation();
  const update = useSettingsStore((state) => state.update);
  const [stepIndex, setStepIndex] = useState(0);
  const [direction, setDirection] = useState<1 | -1>(1);

  const tools = useToolsStore((state) => state.tools);
  const installing = useToolsStore((state) => state.installing);
  const install = useToolsStore((state) => state.install);
  const checks = useToolsStore((state) => state.checks);
  const checkUpdate = useToolsStore((state) => state.checkUpdate);
  const [installErrors, setInstallErrors] = useState<Partial<Record<ToolKind, string>>>({});
  const [installingAll, setInstallingAll] = useState(false);

  const link = useBridgeStatus();

  const [osKey, setOsKey] = useState(settings.opensubtitlesApiKey ?? '');
  const [subdlKey, setSubdlKey] = useState(settings.subdlApiKey ?? '');
  useEffect(() => setOsKey(settings.opensubtitlesApiKey ?? ''), [settings.opensubtitlesApiKey]);
  useEffect(() => setSubdlKey(settings.subdlApiKey ?? ''), [settings.subdlApiKey]);

  const step = STEPS[stepIndex]!;
  const isFirst = stepIndex === 0;
  const isLast = stepIndex === STEPS.length - 1;

  const goTo = useCallback(
    (next: number) => {
      const clamped = Math.max(0, Math.min(STEPS.length - 1, next));
      if (clamped === stepIndex) return;
      setDirection(clamped > stepIndex ? 1 : -1);
      setStepIndex(clamped);
    },
    [stepIndex],
  );

  const goBack = useCallback(() => {
    if (stepIndex > 0) {
      goTo(stepIndex - 1);
    } else if (replay || upgrading) {
      onStart();
    }
  }, [goTo, onStart, replay, stepIndex, upgrading]);

  useBackLayer(stepIndex > 0 || replay || upgrading, goBack);

  useEffect(() => {
    if (IS_MOBILE || (!replay && !upgrading)) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || event.defaultPrevented) return;
      if (document.querySelector('[role="dialog"], [role="listbox"]')) return;
      event.preventDefault();
      onStart();
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [onStart, replay, upgrading]);

  const runInstall = async (tool: ToolKind) => {
    setInstallErrors((current) => ({ ...current, [tool]: undefined }));
    if (await install(tool)) return true;
    const message = useToolsStore.getState().error ?? t('error.network.message');
    setInstallErrors((current) => ({ ...current, [tool]: message }));
    return false;
  };

  const runUpdate = async (tool: ToolKind) => {
    setInstallErrors((current) => ({ ...current, [tool]: undefined }));
    if (!(await checkUpdate(tool))) return;
    if (await runInstall(tool)) void checkUpdate(tool, { quiet: true });
  };

  const engine = tools?.engine ?? {
    name: 'engine' as const,
    available: false,
    path: null,
    version: null,
    source: 'missing' as const,
  };
  const ffmpeg = tools?.ffmpeg ?? {
    name: 'ffmpeg' as const,
    available: false,
    path: null,
    version: null,
    source: 'missing' as const,
  };
  const jsRuntime = tools?.jsRuntime ?? {
    name: 'jsRuntime' as const,
    available: false,
    path: null,
    version: null,
    source: 'missing' as const,
  };

  const missingCoreTools: ToolKind[] = IS_MOBILE
    ? (!engine.available ? ['engine'] : [])
    : [
        ...(!engine.available ? (['engine'] as ToolKind[]) : []),
        ...(!ffmpeg.available ? (['ffmpeg'] as ToolKind[]) : []),
      ];

  const installMissing = async () => {
    if (installingAll || missingCoreTools.length === 0) return;
    setInstallingAll(true);
    try {
      for (const tool of missingCoreTools) {
        await runInstall(tool);
      }
    } finally {
      setInstallingAll(false);
    }
  };

  const pickFolder = async () => {
    const selected = await open({
      directory: true,
      multiple: false,
      defaultPath: settings.downloadDir,
    });
    if (typeof selected === 'string') void update({ downloadDir: selected });
  };

  const lyricsMode = settings.lyrics ?? 'embed';
  const lyricsLabel =
    lyricsMode === 'off'
      ? t('settings.lyricsOff')
      : lyricsMode === 'embed'
        ? t('settings.lyricsEmbed')
        : lyricsMode === 'file'
          ? t('settings.lyricsFile')
          : t('settings.lyricsBoth');

  const coreReadyCount = IS_MOBILE
    ? engine.available
      ? 2
      : 1
    : [engine, ffmpeg].filter((item) => item.available).length;

  return (
    <div className="fixed inset-0 z-[900] flex flex-col bg-bg">
      <header
        className={cn(
          'shrink-0 border-b border-[var(--border)] bg-bg/95',
          IS_MOBILE ? 'px-4 pb-3 pt-4' : 'px-6 py-4',
        )}
      >
        <div className="mx-auto flex w-full max-w-[600px] items-center gap-3">
          <Logo size={28} className="shrink-0" />
          <div className="min-w-0 flex-1">
            <div className="flex items-center gap-2">
              <span className="truncate text-[14px] font-semibold text-fg">{t('onboarding.title')}</span>
              <span className="tabular shrink-0 rounded-full bg-fill px-2 py-0.5 text-[11.5px] font-medium text-fg-muted">
                {t('tour.progress', { current: stepIndex + 1, total: STEPS.length })}
              </span>
            </div>
            <div
              role="tablist"
              aria-label={t('onboarding.title')}
              className="mt-2 flex items-center gap-1.5"
            >
              {STEPS.map((item, idx) => {
                const active = idx === stepIndex;
                const done = idx < stepIndex;
                return (
                  <button
                    key={item.id}
                    type="button"
                    role="tab"
                    aria-selected={active}
                    aria-label={t(item.label)}
                    onClick={() => goTo(idx)}
                    className={cn(
                      'h-1.5 flex-1 cursor-pointer rounded-full transition-colors duration-150 ease-out-quint',
                      'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:ring-offset-1 focus-visible:ring-offset-bg',
                      active ? 'bg-accent' : done ? 'bg-accent/45' : 'bg-fill-active',
                    )}
                  />
                );
              })}
            </div>
          </div>
          <Button variant="ghost" size="sm" onClick={onStart}>
            {t(replay ? 'common.close' : 'onboarding.skip')}
          </Button>
        </div>
      </header>

      <div className="min-h-0 flex-1 overflow-y-auto">
        <div className={cn('mx-auto w-full max-w-[600px]', IS_MOBILE ? 'px-4 py-5' : 'px-6 py-7')}>
          <AnimatePresence mode="wait" initial={false}>
            <motion.div
              key={step.id}
              initial={{ opacity: 0, x: direction * 12 }}
              animate={{ opacity: 1, x: 0 }}
              exit={{ opacity: 0, x: -direction * 10, transition: T.microOut }}
              transition={T.component}
              className="space-y-5"
            >
              {step.id === 'welcome' && (
                <>
                  <div className="text-center">
                    <div className="relative mx-auto flex size-[64px] items-center justify-center">
                      <span
                        aria-hidden="true"
                        className="absolute -inset-6 rounded-full bg-[radial-gradient(closest-side,color-mix(in_srgb,var(--brand-ember)_30%,transparent),color-mix(in_srgb,var(--brand-amber)_10%,transparent)_55%,transparent)]"
                      />
                      <Logo size={64} className="relative" />
                    </div>
                    <h1 className="mt-5 text-balance text-[24px] font-semibold leading-[1.18] tracking-[-0.025em] text-fg">
                      {t(upgrading ? 'onboarding.upgradeTitle' : 'welcome.title')}
                    </h1>
                    <p className="mt-1.5 text-[14px] leading-relaxed text-fg-muted">
                      {t(upgrading ? 'onboarding.upgradeSubtitle' : 'onboarding.welcomeSubtitle')}
                    </p>
                  </div>

                  <SettingGroup>
                    <SettingRow
                      title={t('settings.language')}
                      stacked={IS_MOBILE}
                      control={
                        <div className={IS_MOBILE ? 'w-full' : 'w-[200px]'}>
                          <Segmented
                            size="sm"
                            value={settings.language}
                            options={LANGUAGES.map((entry) => ({ value: entry.code, label: entry.label }))}
                            onChange={(language) => void update({ language: language as LanguageCode })}
                          />
                        </div>
                      }
                    />
                    <SettingRow
                      title={t('settings.theme')}
                      stacked={IS_MOBILE}
                      control={
                        <div className={IS_MOBILE ? 'w-full' : 'w-[272px]'}>
                          <Segmented
                            size="sm"
                            value={settings.theme}
                            options={[
                              { value: 'system', label: t('settings.themeSystem'), icon: SystemTheme },
                              { value: 'light', label: t('settings.themeLight'), icon: Sun },
                              { value: 'dark', label: t('settings.themeDark'), icon: Moon },
                            ]}
                            onChange={(theme) => void update({ theme: theme as ThemePreference })}
                          />
                        </div>
                      }
                    />
                    {IS_MOBILE && (
                      <ToggleRow
                        title={t('settings.amoledDark')}
                        description={t('settings.amoledDarkHint')}
                        checked={Boolean(settings.amoledDark)}
                        onChange={(value) => void update({ amoledDark: value })}
                      />
                    )}
                  </SettingGroup>

                  <SettingGroup title={t('settings.accentColor')}>
                    <div className="px-4 py-3.5">
                      <AccentColorPicker
                        value={settings.accentColor ?? 'orange'}
                        onChange={(accentColor) => void update({ accentColor })}
                      />
                    </div>
                  </SettingGroup>

                  {IS_MOBILE && (
                    <SettingGroup title={t('settings.uiStyle')}>
                      <div className="px-4 py-3.5">
                        <UiStylePicker
                          value={settings.uiStyle ?? 'standard'}
                          onChange={(uiStyle) => void update({ uiStyle })}
                        />
                      </div>
                    </SettingGroup>
                  )}
                </>
              )}

              {step.id === 'tools' && (
                <>
                  <StepHeading
                    icon={<Wrench size={18} />}
                    title={t('onboarding.toolsTitle')}
                    body={t(IS_MOBILE ? 'onboarding.toolsBodyMobile' : 'onboarding.toolsBody')}
                  />

                  {missingCoreTools.length > 0 && (
                    <div className="flex flex-wrap items-center justify-between gap-3 rounded-[var(--radius-card)] border border-[var(--border)] bg-accent-soft px-4 py-3">
                      <p className="min-w-0 flex-1 text-[13px] font-medium text-fg">
                        {t('onboarding.toolsMissingBanner', { n: missingCoreTools.length })}
                      </p>
                      <Button
                        size="sm"
                        variant="primary"
                        icon={<Download size={14} />}
                        loading={installingAll}
                        onClick={() => void installMissing()}
                      >
                        {t('onboarding.installMissing')}
                      </Button>
                    </div>
                  )}

                  <SettingGroup title={t('about.externalTools')}>
                    <ToolCard
                      status={engine}
                      titleKey="settings.engine"
                      hintKey="settings.engineHint"
                      installing={installing.engine}
                      installError={installErrors.engine}
                      check={checks.engine}
                      customPath={settings.enginePath}
                      onInstall={() => void runInstall('engine')}
                      onCheck={() => void runUpdate('engine')}
                      onLocate={(path) => void update({ enginePath: path })}
                      onResetPath={() => void update({ enginePath: null })}
                    />
                    <ToolCard
                      status={ffmpeg}
                      titleKey="settings.ffmpeg"
                      hintKey="settings.ffmpegHint"
                      installing={installing.ffmpeg}
                      installError={installErrors.ffmpeg}
                      check={checks.ffmpeg}
                      customPath={settings.ffmpegPath}
                      optionalNoteKey="setup.ffmpegOptional"
                      onInstall={() => void runInstall('ffmpeg')}
                      onCheck={() => void runUpdate('ffmpeg')}
                      onLocate={(path) => void update({ ffmpegPath: path })}
                      onResetPath={() => void update({ ffmpegPath: null })}
                    />
                    {!IS_MOBILE && (
                      <ToolCard
                        status={jsRuntime}
                        titleKey="settings.jsRuntime"
                        hintKey="settings.jsRuntimeHint"
                        installing={installing.jsRuntime}
                        installError={installErrors.jsRuntime}
                        check={checks.jsRuntime}
                        optionalNoteKey="settings.jsRuntimeOptional"
                        optional
                        onInstall={() => void runInstall('jsRuntime')}
                        onCheck={() => void runUpdate('jsRuntime')}
                      />
                    )}
                  </SettingGroup>

                  {!IS_MOBILE && (
                    <SettingGroup title={t('settings.downloadDir')}>
                      <SettingRow
                        title={
                          <span className="flex items-center gap-2">
                            <Folder size={15} aria-hidden="true" className="shrink-0 text-fg-muted" />
                            <Tooltip label={settings.downloadDir}>
                              <span className="truncate">{truncateMiddle(settings.downloadDir, 46)}</span>
                            </Tooltip>
                          </span>
                        }
                        control={
                          <Button size="sm" variant="secondary" icon={<FolderOpen size={16} />} onClick={() => void pickFolder()}>
                            {t('settings.browse')}
                          </Button>
                        }
                      />
                    </SettingGroup>
                  )}
                </>
              )}

              {step.id === 'connector' && (
                <>
                  <StepHeading
                    icon={<Link size={18} />}
                    title={t(IS_MOBILE ? 'onboarding.connectorTitleMobile' : 'onboarding.connectorTitle')}
                    body={t(IS_MOBILE ? 'onboarding.connectorBodyMobile' : 'onboarding.connectorBody')}
                  />

                  {IS_MOBILE ? (
                    <>
                      <PhoneSessionsCard initialStatus={link} />
                      <SettingGroup title={t('onboarding.stepSettings')}>
                        <ToggleRow
                          title={t('settings.quickDownloadMobile')}
                          description={t('settings.quickDownloadHintMobile')}
                          checked={settings.quickDownload === true}
                          onChange={(value) => void update({ quickDownload: value })}
                        />
                        <ToggleRow
                          title={t('settings.wifiOnly')}
                          description={t('settings.wifiOnlyHint')}
                          checked={settings.wifiOnly === true}
                          onChange={(value) => void update({ wifiOnly: value })}
                        />
                      </SettingGroup>
                    </>
                  ) : (
                    <>
                      <BrowserLinkCard settings={settings} update={update} initialStatus={link} />
                      <SettingGroup title={t('settings.connectorBehavior')}>
                        <ToggleRow
                          title={t('settings.quickDownload')}
                          description={t('settings.quickDownloadHint')}
                          checked={settings.quickDownload === true}
                          onChange={(value) => void update({ quickDownload: value })}
                        />
                        <ToggleRow
                          title={t('settings.sessionFirst')}
                          description={t('settings.sessionFirstHint')}
                          checked={settings.sessionFirst === true}
                          onChange={(value) => void update({ sessionFirst: value })}
                        />
                      </SettingGroup>
                    </>
                  )}
                </>
              )}

              {step.id === 'features' && (
                <>
                  <StepHeading
                    icon={<Sliders size={18} />}
                    title={t('onboarding.featuresTitle')}
                    body={t('onboarding.featuresBody')}
                  />

                  <SettingGroup>
                    <SettingRow
                      title={t('settings.lyrics')}
                      description={t('settings.lyricsHint')}
                      stacked={IS_MOBILE}
                      control={
                        <div className={IS_MOBILE ? 'w-full' : 'w-[220px]'}>
                          <Dropdown
                            value={lyricsMode}
                            options={[
                              { value: 'embed', label: t('settings.lyricsEmbed') },
                              { value: 'file', label: t('settings.lyricsFile') },
                              { value: 'both', label: t('settings.lyricsBoth') },
                              { value: 'off', label: t('settings.lyricsOff') },
                            ]}
                            onChange={(value) => void update({ lyrics: value as LyricsMode })}
                          />
                        </div>
                      }
                    />
                    <ToggleRow
                      title={t('settings.embedMetadata')}
                      description={t('settings.embedMetadataHint')}
                      checked={settings.embedMetadata}
                      onChange={(checked) => void update({ embedMetadata: checked })}
                    />
                    <ToggleRow
                      title={t('settings.skipSponsors')}
                      description={t('settings.skipSponsorsHint')}
                      checked={settings.skipSponsors === true}
                      onChange={(checked) => void update({ skipSponsors: checked })}
                    />
                    {!IS_MOBILE && (
                      <ToggleRow
                        title={t('settings.clipboard')}
                        description={t('settings.clipboardHint')}
                        checked={settings.clipboardMonitoring}
                        onChange={(checked) => void update({ clipboardMonitoring: checked })}
                      />
                    )}
                  </SettingGroup>

                  <SettingGroup
                    title={t('settings.subtitleSites')}
                    description={t('onboarding.subtitleSearchNote')}
                  >
                    <ToggleRow
                      title={t('settings.subtitleSearchEnabled')}
                      description={t('settings.subtitleSearchEnabledHint')}
                      checked={settings.subtitleSearchEnabled === true}
                      onChange={(checked) => void update({ subtitleSearchEnabled: checked })}
                    />
                    {settings.subtitleSearchEnabled === true && (
                      <>
                        <SettingRow
                          title={t('settings.opensubtitlesKey')}
                          description={t('settings.opensubtitlesKeyHint')}
                          stacked={IS_MOBILE}
                          control={
                            <div className={IS_MOBILE ? 'w-full' : 'w-[240px]'}>
                              <TextInput
                                type="password"
                                value={osKey}
                                onChange={(event) => setOsKey(event.target.value)}
                                onBlur={() => {
                                  const trimmed = osKey.trim();
                                  if (trimmed !== (settings.opensubtitlesApiKey ?? '')) {
                                    void update({ opensubtitlesApiKey: trimmed });
                                  }
                                }}
                                autoComplete="off"
                                spellCheck={false}
                                aria-label={t('settings.opensubtitlesKey')}
                              />
                            </div>
                          }
                        />
                        <SettingRow
                          title={t('settings.subdlKey')}
                          description={t('settings.subdlKeyHint')}
                          stacked={IS_MOBILE}
                          control={
                            <div className={IS_MOBILE ? 'w-full' : 'w-[240px]'}>
                              <TextInput
                                type="password"
                                value={subdlKey}
                                onChange={(event) => setSubdlKey(event.target.value)}
                                onBlur={() => {
                                  const trimmed = subdlKey.trim();
                                  if (trimmed !== (settings.subdlApiKey ?? '')) {
                                    void update({ subdlApiKey: trimmed });
                                  }
                                }}
                                autoComplete="off"
                                spellCheck={false}
                                aria-label={t('settings.subdlKey')}
                              />
                            </div>
                          }
                        />
                      </>
                    )}
                  </SettingGroup>
                </>
              )}

              {step.id === 'ready' && (
                <>
                  <StepHeading
                    icon={<Check size={18} />}
                    title={t('onboarding.readyTitle')}
                    body={t(IS_MOBILE ? 'onboarding.readyBodyMobile' : 'onboarding.readyBody')}
                  />

                  <SettingGroup title={t('onboarding.summaryTitle')}>
                    <SummaryRow
                      label={t('onboarding.stepTools')}
                      value={t('settings.advancedToolsSummary', { ready: coreReadyCount, total: 2 })}
                    />
                    <SummaryRow
                      label={t(IS_MOBILE ? 'settings.quickDownloadMobile' : 'settings.quickDownload')}
                      value={t(settings.quickDownload ? 'common.enabled' : 'settings.lyricsOff')}
                    />
                    <SummaryRow label={t('settings.lyrics')} value={lyricsLabel} />
                    <SummaryRow
                      label={t('settings.subtitleSites')}
                      value={t(settings.subtitleSearchEnabled ? 'common.enabled' : 'settings.lyricsOff')}
                    />
                    <SummaryRow
                      label={t('settings.skipSponsors')}
                      value={t(settings.skipSponsors ? 'common.enabled' : 'settings.lyricsOff')}
                    />
                  </SettingGroup>

                  <p className="px-1 text-center text-[12.5px] leading-relaxed text-fg-muted">
                    {t('onboarding.reopenHint')}
                  </p>
                </>
              )}
            </motion.div>
          </AnimatePresence>
        </div>
      </div>

      <footer
        className={cn(
          'shrink-0 border-t border-[var(--border)] bg-bg/95',
          IS_MOBILE ? 'px-4 py-3.5' : 'px-6 py-4',
        )}
      >
        <div className="mx-auto flex w-full max-w-[600px] items-center justify-between gap-3">
          <Button
            variant="ghost"
            size={IS_MOBILE ? 'lg' : 'md'}
            disabled={isFirst && !replay}
            icon={<ChevronLeft size={16} />}
            onClick={goBack}
          >
            {t('common.back')}
          </Button>

          {isLast ? (
            <Button
              variant="cta"
              size={IS_MOBILE ? 'lg' : 'md'}
              icon={<Check size={16} />}
              onClick={onStart}
            >
              {t(replay ? 'common.close' : upgrading ? 'tour.finish' : 'welcome.getStarted')}
            </Button>
          ) : (
            <Button
              variant="primary"
              size={IS_MOBILE ? 'lg' : 'md'}
              onClick={() => goTo(stepIndex + 1)}
            >
              <span className="flex items-center gap-1.5">
                {t('tour.next')}
                <ChevronRight size={16} aria-hidden="true" />
              </span>
            </Button>
          )}
        </div>
      </footer>
    </div>
  );
}

function StepHeading({
  icon,
  title,
  body,
}: {
  icon: React.ReactNode;
  title: string;
  body: string;
}) {
  return (
    <div className="flex items-start gap-3.5">
      <span
        aria-hidden="true"
        className="mt-0.5 flex size-10 shrink-0 items-center justify-center rounded-[12px] bg-accent-soft text-accent"
      >
        {icon}
      </span>
      <div className="min-w-0 flex-1">
        <h1 className="text-[20px] font-semibold leading-tight tracking-[-0.02em] text-fg">
          {title}
        </h1>
        <p className="mt-1 text-[13.5px] leading-relaxed text-fg-muted">{body}</p>
      </div>
    </div>
  );
}

function SummaryRow({ label, value }: { label: string; value: string }) {
  return (
    <div className={cn('flex items-center justify-between gap-4 px-4', IS_MOBILE ? 'py-3.5' : 'py-3')}>
      <span className={cn('min-w-0 truncate text-fg', IS_MOBILE ? 'text-[15px]' : 'text-[13.5px]')}>
        {label}
      </span>
      <span
        className={cn(
          'shrink-0 font-medium text-fg-muted',
          IS_MOBILE ? 'text-[14px]' : 'text-[13px]',
        )}
      >
        {value}
      </span>
    </div>
  );
}
