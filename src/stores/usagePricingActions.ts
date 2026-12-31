import { orchestrationRequest } from "../lib/orchestration/ipc";
import { pricingParams, pricingResult, type PricingRoute } from "../lib/orchestration/pricingRoute";
import { observeLedger, unlockedLedger, type LedgerContext, type WatchLedger } from "./usageLedgerContext";

type Result = "idle" | "pending" | "updated" | "retained" | "unconfirmed" | "superseded";
interface PricingState {
  pricingRevision: number;
  pricingStatus: Result;
}

export interface UsagePricingActions extends PricingState {
  refreshUsagePricing: (route?: PricingRoute, revision?: number) => Promise<boolean>;
}

interface State extends PricingState, LedgerContext {
  fetchUsageSummary: () => Promise<unknown>;
}

export function dropLegacyPricingDraft() {
  // Never deserialize the old, unsubmitted addresses.
  try { window.localStorage.removeItem("taomni.fleet.pricingRoute"); } catch { /* storage unavailable */ }
}

export function mayRefreshPricing(state: LedgerContext) {
  return unlockedLedger(state) && (state.settingsOpen || state.page === "usage");
}

export function usagePricingActions(
  set: (change: Partial<PricingState>) => void,
  get: () => State,
  subscribe: WatchLedger,
): UsagePricingActions {
  let version = 0;
  function invalidate() {
    ++version;
    set({ pricingRevision: get().pricingRevision + 1, pricingStatus: "idle" });
  }
  const unsubscribe = observeLedger(subscribe, invalidate, ["usage-ledger"]);
  if (typeof document !== "undefined") dropLegacyPricingDraft();
  import.meta.hot?.dispose(unsubscribe);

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
