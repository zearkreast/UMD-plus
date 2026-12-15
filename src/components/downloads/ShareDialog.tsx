import { useEffect, useState } from 'react';
import { siDiscord, siTelegram, siWhatsapp } from 'simple-icons';

import { Check, Copy, FolderOpen } from '@/components/ui/icons';
import { Button } from '@/components/ui/Button';
import { Modal } from '@/components/ui/Modal';
import { useTranslation } from '@/i18n';
import { cn } from '@/lib/cn';
import { PROBLEM_TEXT, problemFrom, type FileProblem } from '@/lib/fileProblem';
import { basename } from '@/lib/format';
import * as ipc from '@/services/ipc';
import { useShareStore } from '@/stores/useShareStore';

const TARGETS = [
  { id: 'whatsapp', logo: siWhatsapp },
  { id: 'telegram', logo: siTelegram },
  { id: 'discord', logo: siDiscord },
] as const;

/** The app's own share window, for whichever row asked for it. */
export function ShareDialog() {
  const { t } = useTranslation();
  const { path, open, close } = useShareStore();
  const [copied, setCopied] = useState(false);
  const [problem, setProblem] = useState<FileProblem | null>(null);

  useEffect(() => {
    if (!open) return;
    setCopied(false);
    setProblem(null);
  }, [open, path]);

  const run = async (action: () => Promise<void>, copies: boolean) => {
    setCopied(false);
    setProblem(null);
    try {
      await action();
      setCopied(copies);
    } catch (error) {
      setProblem(problemFrom(error, 'share'));
    }
  };

  const name = path ? basename(path) : '';

  return (
    <Modal
      open={open}
      onClose={close}
      title={t('downloads.share')}
      description={<span className="line-clamp-2 break-all">{name}</span>}
      closeLabel={t('common.close')}
      width={400}
    >
      <div className="grid grid-cols-3 gap-2 pt-1">
        {TARGETS.map(({ id, logo }) => (
          <button
            key={id}
            type="button"
            onClick={() => path && void run(() => ipc.shareTo(path, id), true)}
            className="flex flex-col items-center gap-2 rounded-[12px] py-3 text-[13px] text-fg transition-colors duration-150 ease-out-quint hover:bg-surface-hover active:bg-surface-active"
          >
            <span
              className="flex size-11 items-center justify-center rounded-full text-white"
              style={{ backgroundColor: `#${logo.hex}` }}
            >
              <svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true" className="size-6">
                <path d={logo.path} />
              </svg>
            </span>
            {logo.title}
          </button>
        ))}
      </div>

      <div className="flex gap-2 pt-3">
        <Button
          className="flex-1"
          icon={copied ? <Check size={15} /> : <Copy size={15} />}
          onClick={() => path && void run(() => ipc.copyFile(path), true)}
        >
          {t('share.copy')}
        </Button>
        <Button
          className="flex-1"
          icon={<FolderOpen size={15} />}
          onClick={() => path && void run(() => ipc.revealFile(path), false)}
        >
          {t('share.reveal')}
        </Button>
      </div>

      <p
        role="status"
        className={cn('pb-5 pt-3 text-[12.5px] leading-relaxed', problem ? 'text-error' : 'text-fg-muted')}
      >
        {problem ? t(PROBLEM_TEXT[problem]) : copied ? t('share.copied') : t('share.hint')}
      </p>
    </Modal>
  );
}
