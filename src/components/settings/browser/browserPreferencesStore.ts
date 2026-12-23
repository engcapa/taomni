/**
 * Browser preferences store for Settings → Browser (design §3.4/§5.2).
 *
 * The panel renders the last confirmed server value, never an optimistic
 * value: a failed write keeps the previous route and shows an error with an
 * explicit retry. Writes are serialized so a slow older request cannot
 * overwrite a newer edit, and a revision conflict re-reads the server value
 * and re-applies only the requested change once before reporting failure.
 */
import {resetBrowserPreferences,changedSections} from "./defaults";
import { create } from "zustand";
import { useBrowserStore } from "../../../stores/browserStore";
import type { BrowserBinding } from "../../../lib/ipc/browserIdentity";
import {
  browserPreferencesRead,
  browserPreferencesWrite,
  type BrowserPreferences,
} from "../../../lib/ipc/browser";
import { requestLeaveConfirmation } from "../../../lib/browser/closeCoordinator";

export type BrowserPreferencesSaveLabel =
  | "linkTarget"
  | "search"
  | "searchTemplate"
  | "network"
  | "localHtml"
  | "localProxy"
  | "reset"
  | "other";

interface FailedWrite {
  mutate: (preferences: BrowserPreferences) => BrowserPreferences;
  label: BrowserPreferencesSaveLabel;
}

export interface BrowserPreferencesStoreState {
  ownerVersion: number;
  confirmed: BrowserPreferences | null;
  loading: boolean;
  saving: boolean;
  error: string | null;
  errorKind: "load" | "save" | null;
  justSaved: boolean;
  lastFailed: FailedWrite | null;
  load: (revalidate?: boolean) => Promise<void>;
  refresh: () => Promise<void>;
  save: (
    mutate: (preferences: BrowserPreferences) => BrowserPreferences,
    options?: { label?: BrowserPreferencesSaveLabel },
  ) => Promise<boolean>;
  retry: () => Promise<void>;
  resetDefaults: () => Promise<boolean>;
  clearError: () => void;
}

function errorText(reason: unknown): string {
  if (reason && typeof reason === "object") {
    const candidate = reason as { message?: unknown; code?: unknown; detailId?: unknown };
    if (typeof candidate.message === "string" && candidate.message) return candidate.message;
    if (typeof candidate.code === "string" && candidate.code) return candidate.code;
  }
  if (reason instanceof Error) return reason.message;
  return String(reason ?? "Unexpected error");
}

type WriteOutcome =
  | { ok: true; preferences: BrowserPreferences }
  | { ok: false; error: string };

type ConfirmationOutcome = WriteOutcome | { ok: false; cancelled: true };

// One serialized write chain per module. A failed save never blocks the next
// one, and only the newest attempt publishes status (serialization guarantees
// there is only one in flight at a time).
let writeQueue: Promise<unknown> = Promise.resolve();
let loadPromise: Promise<void> | null = null;
let refreshSequence = 0;

function samePreferences(a: BrowserPreferences, b: BrowserPreferences): boolean {
  try {
    return JSON.stringify(a) === JSON.stringify(b);
  } catch {
    return false;
  }
}

async function writeWithConflictRetry(
  base: BrowserPreferences,
  mutate: (preferences: BrowserPreferences) => BrowserPreferences,
  stillOwned: () => boolean,
): Promise<ConfirmationOutcome> {
  let latest = base;
  for (let attempt = 0; attempt < 2; attempt += 1) {
    if (!stillOwned()) return { ok: false, cancelled: true };
    let next: BrowserPreferences;
    try {
      next = mutate(latest);
    } catch (reason) {
      return { ok: false, error: errorText(reason) };
    }
    if (samePreferences(next, latest)) return { ok: true, preferences: latest };
    try {
      let result = await browserPreferencesWrite(latest.revision, next);
      if (!stillOwned()) return { ok: false, cancelled: true };
      if (result.leaveRequired) {
        // Destructive proxy rebuild (S04/S02): confirm the exact live views
        // before Core blocks old egress or destroys anything. Cancelling keeps
        // the old config, pages and downloads untouched.
        const requirement = result.leaveRequired;
        const confirmed = await requestLeaveConfirmation({
          intent: "switch",
          leave: requirement.items,
          platformLeaveSupported: requirement.platformLeaveSupported,
          generic: requirement.state === "unknown",
          reloadCount: requirement.rebuildViews.length,
        });
        if (!confirmed || !stillOwned()) return { ok: false, cancelled: true };
        result = await browserPreferencesWrite(latest.revision, next, {
          confirmedLeave: requirement.items.map((item) => item.tabId),
          leaveToken: requirement.token,
        });
      }
      if (result.accepted) {
        return {
          ok: true,
          preferences: result.preferences ?? { ...next, revision: result.revision },
        };
      }
      if (result.leaveRequired) {
        return { ok: false, error: "Browser pages changed while confirming; retry to apply the edit." };
      }
      if (!result.conflict) {
        return { ok: false, error: "The browser preference write was rejected." };
      }
    } catch (reason) {
      return { ok: false, error: errorText(reason) };
    }
    // Conflict: re-read the authoritative value, then re-apply only this edit.
    try {
      if (!stillOwned()) return { ok: false, cancelled: true };
      latest = await browserPreferencesRead();
    } catch (reason) {
      return { ok: false, error: errorText(reason) };
    }
  }
  return { ok: false, error: "Browser preferences changed concurrently; retry to apply the edit." };
}

export const useBrowserPreferencesStore = create<BrowserPreferencesStoreState>((set, get) => ({
  ownerVersion: 0,
  confirmed: null,
  loading: false,
  saving: false,
  error: null,
  errorKind: null,
  justSaved: false,
  lastFailed: null,

  load: (revalidate = false) => {
    if (loadPromise) return loadPromise;
    const { confirmed, ownerVersion: owner, saving } = get();
    if (confirmed && !revalidate) return Promise.resolve();
    if (saving) return writeQueue.then(() => {
      if (get().ownerVersion === owner) return get().load(revalidate);
    });
    ++refreshSequence;
    set({ confirmed: null, loading: true, error: null, errorKind: null });
    loadPromise = browserPreferencesRead().then((preferences) => {
      if (owner !== get().ownerVersion) return;
      set({ confirmed: preferences, loading: false, error: null, errorKind: null });
    }).catch((reason: unknown) => {
      if (owner !== get().ownerVersion) return;
      set({ loading: false, error: errorText(reason), errorKind: "load" });
    }).finally(() => {
      if (owner === get().ownerVersion) loadPromise = null;
    });
    return loadPromise;
  },

  refresh: async () => {
    if (get().saving || get().loading) return;
    const read = ++refreshSequence;
    const owner = get().ownerVersion;
    try {
      const preferences = await browserPreferencesRead();
      const current = get();
      if (read !== refreshSequence || current.saving || current.ownerVersion !== owner
          || (current.confirmed && current.confirmed.revision > preferences.revision)) return;
      set((state) => ({
        confirmed: preferences,
        loading: false,
        error: state.errorKind === "load" ? null : state.error,
        errorKind: state.errorKind === "load" ? null : state.errorKind,
      }));
    } catch {
      // Transient broadcast refresh failures keep the last confirmed value.
    }
  },

  save: (mutate, options) => {
    const label = options?.label ?? "other";
    const owner = get().ownerVersion;
    const stillOwned = () => owner === get().ownerVersion;
    const operation = writeQueue.then(async () => {
      if (!stillOwned()) return false;
      const current = get().confirmed;
      if (!current) {
        set({
          error: get().error ?? "Browser settings are not loaded yet.",
          errorKind: "save",
          lastFailed: { mutate, label },
        });
        return false;
      }
      // An older same-owner read can resolve after the write already settled.
      ++refreshSequence;
      set({ saving: true, error: null, errorKind: null, justSaved: false, lastFailed: null });
      const outcome = await writeWithConflictRetry(current, mutate, stillOwned);
      if (!stillOwned()) return false;
      if ("cancelled" in outcome) {
        set({ saving: false, error: null, errorKind: null, lastFailed: null, justSaved: false });
        return false;
      }
      if (outcome.ok) {
        set({
          confirmed: outcome.preferences,
          saving: false,
          error: null,
          errorKind: null,
          lastFailed: null,
          justSaved: true,
        });
        return true;
      }
      set({
        saving: false,
        error: outcome.error,
        errorKind: "save",
        lastFailed: { mutate, label },
        justSaved: false,
      });
      return false;
    });
    writeQueue = operation.catch(() => undefined);
    return operation;
  },

  retry: async () => {
    if (!get().confirmed) {
      await get().load();
      return;
    }
    const failed = get().lastFailed;
    if (!failed) {
      await get().refresh();
      return;
    }
    await get().save(failed.mutate, { label: failed.label });
  },

  resetDefaults: () => get().save(
    resetBrowserPreferences,
    { label: "reset" },
  ),

  clearError: () => set({ error: null, errorKind: null, lastFailed: null }),
}));

// Core remains authoritative. This merely prevents a cached display, queued
// edit, stale read or already-open confirmation from crossing a real rebind.
function ownerKey(binding: BrowserBinding | null): string {
  if (!binding) return "";
  const c = binding.context;
  return JSON.stringify([binding.windowLabel, binding.leaseId, binding.epoch, c.kind, c.contextId, c.generation, c.identityId]);
}
useBrowserStore.subscribe((next, prev) => {
  if (next.identityBinding === prev.identityBinding || ownerKey(next.identityBinding) === ownerKey(prev.identityBinding)) return;
  loadPromise = null;
  writeQueue = Promise.resolve();
  useBrowserPreferencesStore.setState(s => ({
    ownerVersion: s.ownerVersion + 1, confirmed: null, loading: false, saving: false,
    error: null, errorKind: null, justSaved: false, lastFailed: null,
  }));
});

/** Compare two fresh browser preferences for reset-default checks. */
export function isDefaultPreferences(preferences: BrowserPreferences): boolean {
  return changedSections(preferences).sections===0;
}
