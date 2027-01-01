import { create } from "zustand";
import { useBackupSettingsStore } from "./backupSettingsStore";
import { globalRange } from "../lib/backupSettings";
import {
  createBackup,
  deleteBackupItem,
  getDefaultBackupDir,
  inspectBackup,
  listBackupHistory,
  stageRestore,
  type BackupCustomOptions,
  type BackupEntryInfo,
  type BackupInspection,
  type BackupPolicy,
  type BackupResult,
  type BackupScope,
  type StageRestoreResult,
} from "../lib/backup";

interface BackupStore {
  policy: BackupPolicy | null;
  defaultBackupDir: string;
  history: BackupEntryInfo[];
  loading: boolean;
  creating: boolean;
  restoring: boolean;
  lastResult: BackupResult | null;
  error: string | null;

  loadAll: () => Promise<void>;
  refreshHistory: () => Promise<void>;
  updatePolicy: (patch: Partial<BackupPolicy>) => Promise<void>;
  triggerBackup: (params: {
    scope?: BackupScope;
    customOptions?: BackupCustomOptions;
    targetPath?: string;
    password?: string;
  }) => Promise<BackupResult>;
  inspectArchive: (path: string, password?: string) => Promise<BackupInspection>;
  performStageRestore: (
    path: string,
    password?: string,
    vaultPassword?: string,
    reviewId?: string,
    agentRestoreReview?: string,
    agentStagingRecovery?: string,
  ) => Promise<StageRestoreResult>;
  deleteBackup: (fileName: string) => Promise<void>;
  clearError: () => void;
}

let latestHistoryRequest = 0;
export const useBackupStore = create<BackupStore>((set, get) => ({
  policy: null,
  defaultBackupDir: "",
  history: [],
  loading: false,
  creating: false,
  restoring: false,
  lastResult: null,
  error: null,

  clearError: () => set({ error: null }),

  loadAll: async () => {
    set({ loading: true, error: null });
    try {
      const [defaultDir] = await Promise.all([
        getDefaultBackupDir(),
        get().refreshHistory(),
      ]);
      set({ defaultBackupDir: defaultDir });
    } catch (e) {
      set({ error: e instanceof Error ? e.message : String(e) });
    } finally {
      set({ loading: false });
    }
  },

  refreshHistory: async () => {
    const request = ++latestHistoryRequest;
    try {
      const [history] = await Promise.all([listBackupHistory(), useBackupSettingsStore.getState().refresh()]);
      if (request === latestHistoryRequest) set({ history });

    } catch (e) {
      if (request === latestHistoryRequest) {
        set({ error: e instanceof Error ? e.message : String(e) });
      }
    }
  },

  updatePolicy: async (patch) => {
    const settings = useBackupSettingsStore.getState();
    settings.editPolicy(patch);
    const saved = await settings.flush();
    set({ policy: saved.policy });
  },

  triggerBackup: async (params) => {
    set({ creating: true, error: null });
    try {
      const saved = await useBackupSettingsStore.getState().flush();
      const range = globalRange(saved.policy);
      const result = await createBackup({ ...params, scope: range.scope, customOptions: range.customOptions ?? undefined });
      set({ lastResult: result });
      await get().loadAll();
      return result;
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      set({ error: msg });
      throw e;
    } finally {
      set({ creating: false });
    }
  },

  inspectArchive: async (path, password) => {
    return inspectBackup(path, password);
  },

  performStageRestore: async (path, password, vaultPassword, reviewId, agentRestoreReview, agentStagingRecovery) => {
    if (get().restoring) throw new Error("BACKUP_RESTORE_BUSY");
    set({ restoring: true, error: null });
    try {
      return await stageRestore(path, password, vaultPassword, reviewId, agentRestoreReview, agentStagingRecovery);
    } catch (e) {
      // A reviewed dialog owns its errors. A late failure must never replace
      // the next review's state or duplicate a credential alert on the panel.
      if (reviewId === undefined) set({ error: e instanceof Error ? e.message : String(e) });
      throw e;
    } finally {
      set({ restoring: false });
    }
  },

  deleteBackup: async (fileName) => {
    try {
      await deleteBackupItem(fileName);
      await get().refreshHistory();
    } catch (e) {
      set({ error: e instanceof Error ? e.message : String(e) });
      throw e;
    }
  },
}));

// Compatibility consumers observe the same optimistic draft as the settings UI.
useBackupSettingsStore.subscribe((state) => useBackupStore.setState({ policy: state.draft?.policy ?? null }));
