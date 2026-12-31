import { useVaultStore as vault } from "./vaultStore";

export interface LedgerContext {
  connected: boolean;
  generation: string;
  subscriptionId: string | null;
  windowLabel: string;
  capabilities: string[];
  settingsOpen: boolean;
  newRunOpen: boolean;
  page: string;
}

export type WatchLedger = (listener: (next: LedgerContext, prior: LedgerContext) => void) => () => void;

const visible = () => typeof document !== "undefined" && !document.hidden;
const granted = (s: LedgerContext, name: string) => s.capabilities.includes(name);

export function showingUsage(s: LedgerContext) {
  return visible() && s.page === "usage" && !s.settingsOpen && !s.newRunOpen;
}

export function unlockedLedger(s: LedgerContext) {
  const user = vault.getState();
  return visible() && s.connected && s.windowLabel === "main" && !!s.generation && !!s.subscriptionId
    && granted(s, "usage-ledger") && !s.newRunOpen && user.state === "unlocked"
    && !user.requiresUnlock && !user.transitionPending;
}

export function mayReviewAttribution(s: LedgerContext) {
  return showingUsage(s) && unlockedLedger(s) && granted(s, "usage.calendar") && granted(s, "usage.dispatchAttribution");
}

// Observe every transition, including closing and reopening a surface in
// the same React turn. A withdrawal of private summary access must not
// independently erase a pricing edit on the same subscription.
export function observeLedger(subscribe: WatchLedger, invalidate: () => void, grants: string[]) {
  const stopStore = subscribe((next, prior) => {
    if (next.connected !== prior.connected || next.generation !== prior.generation
      || next.windowLabel !== prior.windowLabel || next.subscriptionId !== prior.subscriptionId
      || next.page !== prior.page || next.settingsOpen !== prior.settingsOpen || next.newRunOpen !== prior.newRunOpen
      || grants.some((name) => granted(next, name) !== granted(prior, name))) invalidate();
  });
  const stopVault = vault.subscribe((next, prior) => {
    if (next.securityEpoch !== prior.securityEpoch || next.state !== prior.state
      || next.transitionPending !== prior.transitionPending || next.requiresUnlock !== prior.requiresUnlock) invalidate();
  });
  if (typeof document !== "undefined") document.addEventListener("visibilitychange", invalidate);
  return () => {
    stopStore();
    stopVault();
    if (typeof document !== "undefined") document.removeEventListener("visibilitychange", invalidate);
  };
}
