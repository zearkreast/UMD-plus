import { getCurrentWindow, ProgressBarStatus } from '@tauri-apps/api/window';
import { useEffect } from 'react';

import { translate } from '@/i18n';
import { summarizeActivity } from '@/lib/activity';
import { useQueueStore } from '@/stores/useQueueStore';
import type { DownloadTask } from '@/types';

function taskbarKey(tasks: DownloadTask[]): string {
  const activity = summarizeActivity(tasks);
  if (activity.running === 0) return 'idle';
  return activity.percent == null ? 'run:?' : `run:${Math.floor(activity.percent)}`;
}

/**
 * The queue's progress on the window itself, where it can be seen with the
 * window behind others or down in the tray: the taskbar button fills as the
 * running downloads do, and the title -- what Alt+Tab and the taskbar's
 * preview show -- leads with the figure.
 *
 * Only told when what it shows would change, a whole percent at a time: the
 * queue ticks several times a second, and every tick an IPC call to repaint a
 * taskbar button no one could tell had moved. The store is read through that
 * same key, so the component calling this -- the whole app -- re-renders no
 * more often than the figure changes.
 *
 * Every call is allowed to fail. Neither is anything the app depends on, and a
 * system without a taskbar has no progress bar to set.
 */
export function useTaskbarProgress(enabled: boolean) {
  const key = useQueueStore((state) => taskbarKey(state.tasks));

  useEffect(() => {
    if (!enabled) return;
    const running = key !== 'idle';
    const figure = key.slice('run:'.length);
    const percent = running && figure !== '?' ? Number(figure) : null;

    const window = getCurrentWindow();
    const name = translate('app.fullName');
    if (running) {
      void window
        .setProgressBar(
          percent == null
            ? { status: ProgressBarStatus.Indeterminate }
            : { status: ProgressBarStatus.Normal, progress: percent },
        )
        .catch(() => {});
      void window.setTitle(percent == null ? name : `${percent}% · ${name}`).catch(() => {});
    } else {
      void window.setProgressBar({ status: ProgressBarStatus.None }).catch(() => {});
      void window.setTitle(name).catch(() => {});
    }
  }, [enabled, key]);
}
