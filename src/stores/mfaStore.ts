import { isTauriRuntime } from "../lib/runtime";
import { create } from "zustand";
import { writeText } from "../lib/clipboard";
import { errorText, mfaErrorCode, type MfaErrorCode } from "../lib/mfa/format";
import {
  mfaAdd,
  mfaCodes,
  mfaDelete,
  mfaHotpNext,
  mfaInspect,
  mfaList,
  mfaMarkUsed,
  mfaReorder,
  mfaResetStore,
  mfaSetPrefs,
  mfaUpdate,
} from "../lib/mfa/ipc";
import { moveInCustomOrder } from "../lib/mfa/sort";
import type {
  MfaAccount,
  MfaAccountInput,
  MfaAccountPatch,
  MfaAddResult,
  MfaCode,
  MfaInspectItem,
  MfaPrefs,
  MfaSortMode,
} from "../lib/mfa/types";
import { usePluginFrontendStore } from "./pluginFrontendStore";
import { useVaultStore, vaultSessionIsCurrent as vaultCurrent, invalidateVaultSensitiveResults, requireVaultUnlock } from "./vaultStore";

export type MfaLoadStatus = "idle" | "loading" | "ready" | "error";

interface MfaState {
  status: MfaLoadStatus;
  error: string | null;
  errorCode: MfaErrorCode | null;
  accounts: MfaAccount[];
  codes: Record<string, MfaCode>;
  prefs: MfaPrefs;
  query: string;
  lastCopied: { id: string; at: number } | null;

  load: () => Promise<void>;
  refreshCodes: (ids?: string[]) => Promise<void>;
  inspect: (inputs: MfaAccountInput[]) => Promise<MfaInspectItem[]>;
  addAccounts: (inputs: MfaAccountInput[], skipDuplicates: boolean) => Promise<MfaAddResult>;
  updateAccount: (id: string, patch: MfaAccountPatch) => Promise<MfaAccount>;
  togglePin: (id: string) => Promise<void>;
  deleteAccount: (id: string) => Promise<void>;
  moveAccount: (movingId: string, targetId: string) => Promise<void>;
  hotpNext: (id: string) => Promise<void>;
  /** Copy the current (or next) code; returns the copied digits. */
  copyCode: (id: string, which?: "current" | "next") => Promise<string | null>;
  setSortMode: (mode: MfaSortMode) => Promise<void>;
  setGroupFilter: (group: string) => Promise<void>;
  setQuery: (query: string) => void;
  resetStore: () => Promise<void>;
  clearError: () => void;
}

const DEFAULT_PREFS: MfaPrefs = { sortMode: "custom", groupFilter: "" };

function patchOf(account: MfaAccount): MfaAccountPatch {
  return {
    issuer: account.issuer,
    accountName: account.accountName,
    group: account.group,
    note: account.note,
    pinned: account.pinned,
  };
}

function replaceAccount(accounts: MfaAccount[], next: MfaAccount): MfaAccount[] {
  return accounts.map((account) => (account.id === next.id ? next : account));
}

let syncEpoch = 0;
let resetPending = false;
interface MfaRequestOwner {
  vaultEpoch: number;
  activation: number;
  syncEpoch: number;
}

function currentRequestOwner(): MfaRequestOwner {
  return {
    syncEpoch,
    vaultEpoch: useVaultStore.getState().securityEpoch,
    activation: usePluginFrontendStore.getState().epochs.mfa ?? 0,
  };
}

function requestIsCurrent(owner: MfaRequestOwner): boolean {
  const registry = usePluginFrontendStore.getState();
  return owner.syncEpoch === syncEpoch && !resetPending && vaultCurrent(owner.vaultEpoch) && !registry.pending.has("mfa")
    && owner.activation === (registry.epochs.mfa ?? 0);
}

function requireSession(owner: MfaRequestOwner): void {
  if (!requestIsCurrent(owner)) throw new Error("VAULT_LOCKED");
}

let codesInFlight: { owner: MfaRequestOwner; promise: Promise<void> } | null = null;
export const useMfaStore = create<MfaState>((set, get) => {
  /** Record an IPC failure; a locked vault sends the tab back to its gate. */
  const fail = (err: unknown, owner: MfaRequestOwner): never => {
    if (!requestIsCurrent(owner)) throw err;
    const code = mfaErrorCode(err);
    if (code === "VAULT_LOCKED") {
      requireVaultUnlock();
      set({ status: "error", error: errorText(err), errorCode: code });
      void useVaultStore.getState().refresh().catch(() => undefined);
    } else set({ error: errorText(err), errorCode: code });
    throw err;
  };

  return {
    status: "idle",
    error: null,
    errorCode: null,
    accounts: [],
    codes: {},
    prefs: DEFAULT_PREFS,
    query: "",
    lastCopied: null,

    load: async () => {
      const owner = currentRequestOwner();
      if (!requestIsCurrent(owner)) return;
      set({ status: "loading", error: null, errorCode: null });
      try {
        const snapshot = await mfaList();
        if (!requestIsCurrent(owner)) return;
        set({ accounts: snapshot.accounts, prefs: snapshot.prefs ?? DEFAULT_PREFS });
        await get().refreshCodes();
        if (!requestIsCurrent(owner)) return;
        set({ status: "ready" });
      } catch (err) {
        if (!requestIsCurrent(owner)) return;
        set({ status: "error" });
        try {
          fail(err, owner);
        } catch {
          // Surfaced through state; callers render the error panel.
        }
      }
    },

    refreshCodes: async (ids) => {
      const owner = currentRequestOwner();
      if (!requestIsCurrent(owner)) return;
      if (codesInFlight && requestIsCurrent(codesInFlight.owner) && !ids) return codesInFlight.promise;
      const run = (async () => {
        try {
          const list = await mfaCodes(ids);
          if (!requestIsCurrent(owner)) return;
          set((state) => {
            const codes = ids ? { ...state.codes } : {};
            for (const code of list) codes[code.id] = code;
            return { codes };
          });
        } catch (err) {
          if (requestIsCurrent(owner)) fail(err, owner);
        }
      })();
      if (!ids) {
        const pending = { owner, promise: run.finally(() => {
          if (codesInFlight === pending) codesInFlight = null;
        }) };
        codesInFlight = pending;
        return pending.promise;
      }
      return run;
    },

    inspect: async (inputs) => {
      const owner = currentRequestOwner();
      requireSession(owner);
      try {
        const result = await mfaInspect(inputs);
        requireSession(owner);
        return result;
      } catch (err) {
        return fail(err, owner);
      }
    },

    addAccounts: async (inputs, skipDuplicates) => {
      const owner = currentRequestOwner();
      requireSession(owner);
      try {
        const result = await mfaAdd(inputs, skipDuplicates);
        requireSession(owner);
        if (result.added.length > 0) {
          set((state) => ({ accounts: [...state.accounts, ...result.added], error: null, errorCode: null }));
          await get().refreshCodes(result.added.map((account) => account.id));
        }
        requireSession(owner);
        return result;
      } catch (err) {
        return fail(err, owner);
      }
    },

    updateAccount: async (id, patch) => {
      const owner = currentRequestOwner();
      requireSession(owner);
      try {
        const updated = await mfaUpdate(id, patch);
        requireSession(owner);
        set((state) => ({ accounts: replaceAccount(state.accounts, updated) }));
        return updated;
      } catch (err) {
        return fail(err, owner);
      }
    },

    togglePin: async (id) => {
      const account = get().accounts.find((entry) => entry.id === id);
      if (!account) return;
      await get().updateAccount(id, { ...patchOf(account), pinned: !account.pinned });
    },

    deleteAccount: async (id) => {
      const owner = currentRequestOwner();
      requireSession(owner);
      try {
        await mfaDelete(id);
        requireSession(owner);
        set((state) => {
          const codes = { ...state.codes };
          delete codes[id];
          return { accounts: state.accounts.filter((account) => account.id !== id), codes };
        });
      } catch (err) {
        fail(err, owner);
      }
    },

    moveAccount: async (movingId, targetId) => {
      const owner = currentRequestOwner();
      requireSession(owner);
      const order = moveInCustomOrder(get().accounts, movingId, targetId);
      const previous = get().accounts;
      const rank = new Map(order.map((id, index) => [id, index]));
      set({ accounts: previous.map((account) => ({ ...account, sortOrder: rank.get(account.id) ?? account.sortOrder })) });
      try {
        await mfaReorder(order);
      } catch (err) {
        if (requestIsCurrent(owner)) set({ accounts: previous });
        fail(err, owner);
      }
    },

    hotpNext: async (id) => {
      const owner = currentRequestOwner();
      requireSession(owner);
      try {
        const code = await mfaHotpNext(id);
        requireSession(owner);
        set((state) => ({
          codes: { ...state.codes, [id]: code },
          accounts: state.accounts.map((account) => (account.id === id ? { ...account, counter: code.counter } : account)),
        }));
      } catch (err) {
        fail(err, owner);
      }
    },

    copyCode: async (id, which = "current") => {
      const owner = currentRequestOwner();
      if (!requestIsCurrent(owner)) return null;
      const code = get().codes[id];
      const digits = which === "next" ? code?.nextCode : code?.code;
      if (!digits) return null;
      await writeText(digits);
      if (!requestIsCurrent(owner)) return null;
      set({ lastCopied: { id, at: Date.now() } });
      // Usage feeds the recent/frequent sorts; a failure here must not undo the copy.
      void mfaMarkUsed(id)
        .then((updated) => {
          if (requestIsCurrent(owner)) set((state) => ({ accounts: replaceAccount(state.accounts, updated) }));
        })
        .catch(() => undefined);
      return digits;
    },

    setSortMode: async (mode) => {
      const owner = currentRequestOwner();
      requireSession(owner);
      const prefs = { ...get().prefs, sortMode: mode };
      set({ prefs });
      await mfaSetPrefs(prefs).catch((err: unknown) => fail(err, owner));
    },

    setGroupFilter: async (group) => {
      const owner = currentRequestOwner();
      requireSession(owner);
      const prefs = { ...get().prefs, groupFilter: group };
      set({ prefs });
      await mfaSetPrefs(prefs).catch((err: unknown) => fail(err, owner));
    },

    setQuery: (query) => set({ query }),

    resetStore: async () => {
      const owner = currentRequestOwner();
      requireSession(owner);
      resetPending = true;
      owner.vaultEpoch = invalidateVaultSensitiveResults();
      set({ status: "loading" });
      try {
        await mfaResetStore();
      } catch (err) {
        resetPending = false;
        if (requestIsCurrent(owner)) set({ status: "error" });
        fail(err, owner);
      } finally {
        resetPending = false;
      }
      requireSession(owner);
      set({ accounts: [], codes: {} });
      await get().load();
    },

    clearError: () => set({ error: null, errorCode: null }),
  };
});

function clearSensitiveMfaState() {
  codesInFlight = null;
  useMfaStore.setState({ status: "idle", accounts: [], codes: {}, error: null, errorCode: null, lastCopied: null });
}

// A lock or module transition invalidates prior work before the native
// operation finishes, including code requests from the floating window.
useVaultStore.subscribe((next, previous) => {
  if (next.securityEpoch === previous.securityEpoch && (next.state === "unlocked" || next.state === previous.state)) return;
  clearSensitiveMfaState();
});
usePluginFrontendStore.subscribe((next, previous) => {
  if (next.epochs.mfa !== previous.epochs.mfa) clearSensitiveMfaState();
});

// One store per WebView. Discard stale code replies even if the Vault and the
// plugin stayed open during an import or removal on another surface.
if (isTauriRuntime()) {
  void import("@tauri-apps/api/event").then(({ listen }) => listen("taomni://mfa-changed", () => {
    const active = useMfaStore.getState().status !== "idle";
    syncEpoch++;
    clearSensitiveMfaState();
    if (active && useVaultStore.getState().state === "unlocked") void useMfaStore.getState().load();
  })).catch(() => undefined);
}
