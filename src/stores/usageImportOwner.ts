import type { UsageScanState } from "../lib/orchestration/usageImport";
import { useVaultStore as vault } from "./vaultStore";

export interface ImportOwner {
  revision: number;
  source: boolean;
  progress: boolean;
  subscription: boolean;
}

interface State {
  connected: boolean;
  generation: string;
  windowLabel: string;
  capabilities: string[];
  subscriptionId: string | null;
  importOwner: ImportOwner;
}

const source = (s: State) => s.capabilities.includes("usage.import.source");
const progress = (s: State) => s.capabilities.includes("usage.import.progress");
const subscribed = (s: State) => !!s.subscriptionId;

export function importAllowed(state: State, owner: ImportOwner) {
  const user = vault.getState();
  return state.importOwner === owner && state.connected && !!state.generation && !!state.windowLabel
    && user.state === "unlocked" && !user.transitionPending && !user.requiresUnlock
    && typeof document !== "undefined" && !document.hidden
    && (!owner.subscription || subscribed(state))
    && (!owner.source || source(state)) && (!owner.progress || progress(state));
}

export type WatchImport = (listener: (current: State, prior: State) => void) => () => void;

export function observeImportOwner(
  set: (change: { importOwner: ImportOwner; usageScan: UsageScanState | null }) => void,
  get: () => State,
  subscribe: WatchImport,
): ImportOwner {
  // Store lifetime matters here. A scan may outlive the Settings panel.
  // React may batch a revocation and a restoration into a single render.
  function renew(newGeneration = false) {
    const state = get();
    const prior = state.importOwner;
    set({ usageScan: null, importOwner: {
      revision: prior.revision + 1,
      // Within a generation, never downgrade to a legacy call after
      // verification, status or a subscription was previously required.
      source: source(state) || (!newGeneration && prior.source),
      progress: progress(state) || (!newGeneration && prior.progress),
      subscription: subscribed(state) || (!newGeneration && prior.subscription),
    } });
  }
  const offStore = subscribe((next, prior) => {
    const changed = next.generation !== prior.generation;
    if (changed || next.connected !== prior.connected || next.windowLabel !== prior.windowLabel
      || source(next) !== source(prior) || progress(next) !== progress(prior)
      || subscribed(next) !== subscribed(prior)) renew(changed);
  });
  const offVault = vault.subscribe((next, prior) => {
    if (next.securityEpoch !== prior.securityEpoch || next.state !== prior.state
      || next.transitionPending !== prior.transitionPending || next.requiresUnlock !== prior.requiresUnlock) renew();
  });
  const visibility = () => renew();
  if (typeof document !== "undefined") document.addEventListener("visibilitychange", visibility);
  import.meta.hot?.dispose(() => {
    offStore();
    offVault();
    document.removeEventListener("visibilitychange", visibility);
  });
  return { revision: 0, source: false, progress: false, subscription: false };
}
