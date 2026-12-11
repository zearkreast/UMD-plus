import { create } from 'zustand';

interface ShareState {
  /** The file the share dialog is about; kept while it animates away. */
  path: string | null;
  open: boolean;
  show: (path: string) => void;
  close: () => void;
}

export const useShareStore = create<ShareState>((set) => ({
  path: null,
  open: false,
  show: (path) => set({ path, open: true }),
  close: () => set({ open: false }),
}));
