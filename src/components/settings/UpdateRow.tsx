import { AnimatePresence, motion } from 'motion/react';
import { useEffect, useState } from 'react';

import { Button } from '@/components/ui/Button';
import { InlineNotice } from '@/components/ui/InlineNotice';
import { Progress } from '@/components/ui/Progress';
import { SettingRow } from '@/components/ui/SettingRow';
import { useTranslation } from '@/i18n';
import type { TranslationKey } from '@/i18n';
import { T } from '@/lib/motion';
import { IS_MOBILE } from '@/lib/platform';
import * as ipc from '@/services/ipc';
import { useSettingsStore } from '@/stores/useSettingsStore';
import { selectInstallsItself, useUpdateStore } from '@/stores/useUpdateStore';

/**
 * Which build this is, how it stands against the released one, and a way to
 * ask now rather than at the next launch. A row for a `ListGroup`, like any
 * `SettingRow`.
 *
 * The app's own update attempts fail without a word -- being offline is normal
 * -- and leave at most a changed status here. Only a check the user started
 * from this row answers with an error.
 *
 * With automatic updates off, the desktop's check only looks: a build it
 * finds turns the button into Update, and nothing is fetched until that.
 */
export function UpdateRow() {
  const { t } = useTranslation();
  const update = useUpdateStore((state) => state.update);
  const phase = useUpdateStore((state) => state.phase);
  const checked = useUpdateStore((state) => state.checked);
  const stalled = useUpdateStore((state) => state.stalled);
  const progress = useUpdateStore((state) => state.progress);
  const autoUpdate = useSettingsStore((state) => state.settings?.autoUpdate);
  const installsItself = useUpdateStore((state) => selectInstallsItself(state, autoUpdate));
  // Null until the backend has answered, so the row does not name a build it
  // has not been told about yet.
  const [commit, setCommit] = useState<string | null>(null);
  const [checking, setChecking] = useState(false);
  const [problem, setProblem] = useState<TranslationKey | null>(null);

  useEffect(() => {
    void ipc
      .getBuildCommit()
      .then(setCommit)
      .catch(() => setCommit(''));
  }, []);

  const run = async () => {
    setProblem(null);
    setChecking(true);
    try {
      const { check, install } = useUpdateStore.getState();
      const found = await check(true);
      // On the phone the prompt has opened by now. The desktop has none: the
      // build is staged here, and `DesktopUpdater` installs it as soon as
      // nothing is running.
      if (found && !IS_MOBILE && autoUpdate === true) {
        await install();
        if (useUpdateStore.getState().phase === 'failed') setProblem('update.failed');
      }
    } catch {
      setProblem('update.checkFailed');
    } finally {
      setChecking(false);
    }
  };

  const installNow = async () => {
    setProblem(null);
    await useUpdateStore.getState().install(true);
    if (useUpdateStore.getState().phase === 'failed') setProblem('update.failed');
  };

  const status = ((): TranslationKey | null => {
    if (phase === 'downloading') return 'update.downloading';
    if (phase === 'failed' || stalled) return 'update.notInstalled';
    if (update) return !IS_MOBILE && installsItself ? 'update.waiting' : 'update.title';
    return checked ? 'update.current' : null;
  })();

  // A build made outside a git checkout has no commit to be named by.
  const named = commit ? t('update.build', { commit: commit.slice(0, 7) }) : t('update.buildUnknown');
  const build = commit === null ? null : named;
  const busy = phase === 'downloading' || phase === 'applying';
  const offer = !IS_MOBILE && update !== null && !installsItself && !busy && autoUpdate !== true;
  // The phone's prompt may have been put off for this build, or closed; a
  // build that was found is installed from here too, beside the check.
  const phoneOffer = IS_MOBILE && update !== null && !busy;
  // How much of the build is here, over the line that says it is coming;
  // without a size yet the bar runs indeterminate.
  const total = progress?.totalBytes ?? update?.assetSize ?? null;
  const percent =
    progress && total ? Math.min(100, (progress.receivedBytes / total) * 100) : null;
  const downloading = phase === 'downloading';

  return (
    <SettingRow
      // Holds its line while the backend is still being asked.
      title={
        <>
          <span className="block min-h-[1lh] tabular-nums">{build}</span>
          <AnimatePresence initial={false}>
            {downloading && (
              <motion.div
                key="progress"
                initial={{ opacity: 0, height: 0 }}
                animate={{ opacity: 1, height: 'auto', transition: T.component }}
                exit={{ opacity: 0, height: 0, transition: T.microOut }}
                className="overflow-hidden"
              >
                <Progress value={percent} className="mb-0.5 mt-2" label={t('update.downloading')} />
              </motion.div>
            )}
          </AnimatePresence>
        </>
      }
      description={
        downloading ? (
          <span className="tabular-nums">
            {t('update.downloading')}
            {percent != null && ` ${Math.round(percent)}%`}
          </span>
        ) : (
          status && t(status)
        )
      }
      control={
        offer ? (
          <Button size="sm" variant="primary" onClick={() => void installNow()}>
            {t('update.install')}
          </Button>
        ) : (
          <div className="flex items-center gap-2">
            <Button
              size="sm"
              variant="secondary"
              loading={checking}
              disabled={busy}
              onClick={() => void run()}
            >
              {t('update.check')}
            </Button>
            <AnimatePresence initial={false}>
              {phoneOffer && (
                <motion.div
                  key="install"
                  initial={{ opacity: 0, scale: 0.85, x: -8 }}
                  animate={{ opacity: 1, scale: 1, x: 0, transition: T.component }}
                  exit={{ opacity: 0, scale: 0.9, transition: T.microOut }}
                >
                  <Button size="sm" variant="primary" onClick={() => void installNow()}>
                    {t('update.install')}
                  </Button>
                </motion.div>
              )}
            </AnimatePresence>
          </div>
        )
      }
    >
      {problem && (
        <InlineNotice tone="error" className="-mt-2 w-full">
          {t(problem)}
        </InlineNotice>
      )}
    </SettingRow>
  );
}
