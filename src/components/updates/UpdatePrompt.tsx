import { useEffect } from 'react';

import { Download, Retry } from '@/components/ui/icons';
import { Button } from '@/components/ui/Button';
import { Modal } from '@/components/ui/Modal';
import { Progress } from '@/components/ui/Progress';
import { useTranslation } from '@/i18n';
import { formatBytes, formatDate } from '@/lib/format';
import * as ipc from '@/services/ipc';
import { useSettingsStore } from '@/stores/useSettingsStore';
import { useUpdateStore } from '@/stores/useUpdateStore';

/**
 * Returning to the app counts as opening it, but a phone switches between apps
 * constantly; a check this long after the last one is plenty.
 */
const RECHECK_AFTER_MS = 30 * 60 * 1000;

/**
 * Looks for a newer build each time the phone app is opened, and offers it;
 * with automatic updates off, only when the About page's check finds one.
 *
 * Nothing is shown while the check runs or when it finds nothing -- the app
 * simply carries on -- so the only visible trace of a check is an update.
 */
export function UpdatePrompt() {
  const { t, language } = useTranslation();
  const update = useUpdateStore((state) => state.update);
  const open = useUpdateStore((state) => state.open);
  const phase = useUpdateStore((state) => state.phase);
  const progress = useUpdateStore((state) => state.progress);
  const error = useUpdateStore((state) => state.error);
  const install = useUpdateStore((state) => state.install);
  const postpone = useUpdateStore((state) => state.postpone);
  const autoUpdate = useSettingsStore((state) => state.settings?.autoUpdate);

  useEffect(() => {
    if (autoUpdate !== true) return;
    const { check } = useUpdateStore.getState();
    void check();

    const onVisible = () => {
      if (document.visibilityState !== 'visible') return;
      const state = useUpdateStore.getState();
      if (Date.now() - state.lastCheckedAt >= RECHECK_AFTER_MS) void state.check();
    };
    document.addEventListener('visibilitychange', onVisible);
    return () => document.removeEventListener('visibilitychange', onVisible);
  }, [autoUpdate]);

  // Whoever asked for the download, the bar follows it.
  useEffect(() => {
    const unlisten = ipc.onUpdateProgress((value) => useUpdateStore.getState().setProgress(value));
    return () => void unlisten.then((off) => off());
  }, []);

  if (!update) return null;

  const busy = phase === 'downloading';
  const total = progress?.totalBytes ?? update.assetSize;
  const received = progress?.receivedBytes ?? 0;
  const fetched = busy && progress != null && received >= total;
  const percent = total > 0 ? (received / total) * 100 : null;
  const published = update.publishedAt ? Date.parse(update.publishedAt) : NaN;

  const body = (() => {
    if (phase === 'failed' && error) {
      return error.code === 'permission' ? t('update.permission') : t('update.failed');
    }
    if (phase === 'ready') return t('update.installerOpened');
    return t('update.body');
  })();

  return (
    <Modal
      open={open}
      // The download cannot be abandoned half way from here, so the prompt
      // stays until it has handed over to the installer.
      onClose={busy ? () => {} : postpone}
      title={t('update.title')}
      description={body}
      closeLabel={t('common.close')}
      footer={
        <>
          <Button variant="ghost" onClick={postpone} disabled={busy}>
            {phase === 'ready' ? t('common.close') : t('update.later')}
          </Button>
          <Button
            variant="primary"
            data-autofocus
            loading={busy}
            icon={phase === 'failed' ? <Retry size={15} /> : <Download size={15} />}
            onClick={() => void install()}
          >
            {phase === 'failed' ? t('update.retry') : t('update.install')}
          </Button>
        </>
      }
    >
      <div className="pb-3">
        {busy ? (
          <div className="rounded-[var(--radius-control)] bg-surface-sunken p-3">
            <div className="tabular mb-2 flex items-center justify-between text-[12.5px] text-fg-muted">
              <span>{fetched ? t('update.preparing') : t('update.downloading')}</span>
              <span>
                {formatBytes(received)} / {formatBytes(total)}
              </span>
            </div>
            <Progress value={fetched ? null : percent} label={t('update.downloading')} />
          </div>
        ) : (
          <div className="tabular flex flex-wrap gap-x-4 gap-y-1 text-[12.5px] text-fg-muted">
            <span>
              {t('update.size')}: {formatBytes(update.assetSize)}
            </span>
            {Number.isFinite(published) && <span>{formatDate(published, language)}</span>}
          </div>
        )}
      </div>
    </Modal>
  );
}
