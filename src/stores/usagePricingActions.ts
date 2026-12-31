import { orchestrationRequest } from "../lib/orchestration/ipc";
import { pricingParams, pricingResult, type PricingRoute } from "../lib/orchestration/pricingRoute";
import { useVaultStore as vault } from "./vaultStore";

type Result = "idle" | "pending" | "updated" | "retained" | "unconfirmed" | "superseded";
interface PricingState {
  pricingRevision: number;
  pricingStatus: Result;
}

export interface UsagePricingActions extends PricingState {
  refreshUsagePricing: (route?: PricingRoute, revision?: number) => Promise<boolean>;
}

interface State extends PricingState {
  connected: boolean;
  generation: string;
  subscriptionId: string | null;
  windowLabel: string;
  capabilities: string[];
  settingsOpen: boolean;
  newRunOpen: boolean;
  page: string;
  fetchUsageSummary: () => Promise<unknown>;
}

const ledger = (s: State) => s.capabilities.includes("usage-ledger");

export function dropLegacyPricingDraft() {
  // Never deserialize the old, unsubmitted addresses.
  try { window.localStorage.removeItem("taomni.fleet.pricingRoute"); } catch { /* storage unavailable */ }
}

export function mayRefreshPricing(state: State) {
  const user = vault.getState();
  return state.connected && state.windowLabel === "main" && !!state.generation && !!state.subscriptionId
    && ledger(state) && !state.newRunOpen && (state.settingsOpen || state.page === "usage")
    && typeof document !== "undefined" && !document.hidden
    && user.state === "unlocked" && !user.requiresUnlock && !user.transitionPending;
}

export function usagePricingActions(
  set: (change: Partial<PricingState>) => void,
  get: () => State,
  subscribe: (listener: (current: State, prior: State) => void) => () => void,
): UsagePricingActions {
  let version = 0;
  // React can coalesce closing and reopening the same settings panel.
  // Observe loss at the store boundary, even while a refresh is in flight.
  function invalidate() {
    ++version;
    set({ pricingRevision: get().pricingRevision + 1, pricingStatus: "idle" });
  }
  const stopStore = subscribe((next, prior) => {
    if (next.connected !== prior.connected || next.generation !== prior.generation
      || next.windowLabel !== prior.windowLabel || next.subscriptionId !== prior.subscriptionId
      || next.page !== prior.page || next.settingsOpen !== prior.settingsOpen || next.newRunOpen !== prior.newRunOpen
      || ledger(next) !== ledger(prior)) invalidate();
  });
  const stopVault = vault.subscribe((next, prior) => {
    if (next.securityEpoch !== prior.securityEpoch || next.state !== prior.state
      || next.transitionPending !== prior.transitionPending || next.requiresUnlock !== prior.requiresUnlock) invalidate();
  });
  if (typeof document !== "undefined") {
    document.addEventListener("visibilitychange", invalidate);
    dropLegacyPricingDraft();
  }
  import.meta.hot?.dispose(() => {
    stopStore();
    stopVault();
    if (typeof document !== "undefined") document.removeEventListener("visibilitychange", invalidate);
  });

  return {
    pricingRevision: 0,
    pricingStatus: "idle",
    refreshUsagePricing: async (route, renderedRevision) => {
      const state = get();
      const revision = renderedRevision ?? state.pricingRevision;
      // A rendered form is single-use while pending, including a second
      // click in the same React turn. A new programmatic request supersedes it.
      if (renderedRevision !== undefined && state.pricingStatus === "pending") return false;
      if (!mayRefreshPricing(state) || revision !== state.pricingRevision || (route && !state.settingsOpen)) return false;
      const params = pricingParams(route);
      if (!params) return false;
      const token = ++version;
      const current = () => token === version && revision === get().pricingRevision && mayRefreshPricing(get());
      const requestId = "usage-prices-" + crypto.randomUUID();
      set({ pricingStatus: "pending" });
      if (!current()) return false;
      const response = await orchestrationRequest("usage.pricing_refresh", params, requestId);
      if (!current()) return false;
      if (!response?.ok || response.requestId !== requestId || !pricingResult(response.result, params)) {
        const replaced = response?.requestId === requestId && !response.ok
          && response.error?.messageKey === "orch.error.pricingRefreshSuperseded";
        set({ pricingStatus: replaced ? "superseded" : "unconfirmed" });
        return false;
      }
      await get().fetchUsageSummary();
      if (!current()) return false;
      set({ pricingStatus: response.result?.preservedTrustedTable ? "retained" : "updated" });
      return true;
    },
  };
}
