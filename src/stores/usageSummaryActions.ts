import { orchestrationRequest, type UsageSummaryReport } from "../lib/orchestration/ipc";
import { verifiedUsage } from "../lib/orchestration/usageCalendar";
import { useVaultStore } from "./vaultStore";

export type UsageRange = "7d" | "30d" | "92d" | "all";

interface UsageState {
  usageSummary: UsageSummaryReport | null;
  usageAttributionEpoch: number | null;
  usageRange: UsageRange;
  usageSource: string;
  usageLoading: boolean;
  usageFailed: boolean;
}

export interface UsageSummaryActions extends UsageState {
  fetchUsageSummary: (range?: UsageRange, source?: string) => Promise<UsageSummaryReport | null>;
  refreshUsagePricing: (opts?: {
    proxyMode?: "settings" | "custom" | "direct";
    proxyUrl?: string;
    endpointUrl?: string;
    directMode?: boolean;
  }) => Promise<boolean>;
}

interface Context extends UsageSummaryActions {
  windowLabel: string;
  capabilities: string[];
  generation: string;
  connected: boolean;
}

let usageSummaryVersion = 0;
let pricingRefreshVersion = 0;
export function invalidateUsageRequests() {
  ++usageSummaryVersion;
  ++pricingRefreshVersion;
}

// Legacy totals may be visible while locked. A dispatch breakdown must
// never remain in memory across an authority or window change.
export function clearPrivateUsage(state: UsageState): Partial<UsageState> {
  return state.usageAttributionEpoch != null || state.usageSummary?.dispatchAttribution
    ? { usageAttributionEpoch: null, usageSummary: null } : {};
}

export function usageSummaryActions(
  set: (change: Partial<UsageState> & { error?: string | null }) => void,
  get: () => Context,
): Pick<UsageSummaryActions, "fetchUsageSummary" | "refreshUsagePricing"> {
  const unsubscribe = useVaultStore.subscribe((vault, previous) => {
    if (vault.securityEpoch === previous.securityEpoch && !vault.requiresUnlock
      && vault.state !== "locked" && !vault.transitionPending) return;
    const state = get();
    if (state.usageAttributionEpoch != null || state.usageSummary?.dispatchAttribution) set(clearPrivateUsage(state));
  });
  import.meta.hot?.dispose(unsubscribe);

  return {
    fetchUsageSummary: async (range, source) => {
      const state = get();
      if (!state.connected) return null;
      const version = ++usageSummaryVersion;
      const nextRange = range ?? state.usageRange;
      const nextSource = source ?? state.usageSource;
      const named = state.capabilities.includes("usage.calendar");
      set({ usageRange: nextRange, usageSource: nextSource, usageLoading: true,
        usageFailed: state.usageFailed && nextRange === state.usageRange && nextSource === state.usageSource,
        ...(named || nextRange !== state.usageRange || nextSource !== state.usageSource ? { usageSummary: null, usageAttributionEpoch: null } : {}) });
      const days = nextRange === "7d" ? 7 : nextRange === "30d" ? 30 : nextRange === "92d" ? 92 : null;
      const sourceParam = nextSource === "all" ? {} : { source: nextSource };
      const vault = useVaultStore.getState();
      const attribution = named && state.capabilities.includes("usage.dispatchAttribution")
        && state.windowLabel === "main" && !!state.generation
        && vault.state !== "locked" && !vault.requiresUnlock && !vault.transitionPending;
      const query = { timezoneName: Intl.DateTimeFormat().resolvedOptions().timeZone, calendarDays: days, ...sourceParam,
        ...(attribution ? { dispatchAttribution: true, generation: state.generation } : {}) };
      const params = named ? query : {
        timezoneOffsetMinutes: -new Date().getTimezoneOffset(), ...sourceParam,
        ...(days === null ? {} : { fromMs: Date.now() - days * 86_400_000 }),
      };
      const requestId = "usage-summary-" + crypto.randomUUID();
      const resp = await orchestrationRequest<UsageSummaryReport>("usage.summary", params, requestId);
      if (version !== usageSummaryVersion || state.generation !== get().generation || !get().connected) return null;
      const current = useVaultStore.getState();
      if (attribution && (!get().capabilities.includes("usage.calendar") || current.securityEpoch !== vault.securityEpoch || current.state === "locked"
        || current.requiresUnlock || current.transitionPending || get().windowLabel !== "main"
        || !get().capabilities.includes("usage.dispatchAttribution"))) {
        set({ usageLoading: false, usageSummary: null, usageAttributionEpoch: null });
        return null;
      }
      if (!resp?.ok || !resp.result || (!attribution && Object.hasOwn(resp.result, "dispatchAttribution"))
        || (named && (resp.requestId !== requestId || !verifiedUsage(resp.result, query)))) {
        set({ usageLoading: false, usageFailed: true, usageSummary: null, usageAttributionEpoch: null });
        return null;
      }
      set({ usageSummary: resp.result, usageLoading: false, usageFailed: false,
        usageAttributionEpoch: attribution ? vault.securityEpoch : null });
      return resp.result;
    },

    refreshUsagePricing: async (opts) => {
      const state = get();
      if (!state.connected) return false;
      const version = ++pricingRefreshVersion;
      const isCurrent = () => version === pricingRefreshVersion
        && state.generation === get().generation && get().connected;
      // A retry with no options keeps the proxy and endpoint stored by Core.
      const params: Record<string, unknown> = {};
      if (opts) {
        const proxyMode = opts.proxyMode ?? (opts.directMode ? "direct" : "settings");
        params.proxyMode = proxyMode;
        params.directMode = proxyMode === "direct";
        if (proxyMode === "custom" && opts.proxyUrl?.trim()) {
          params.proxyUrl = opts.proxyUrl.trim();
        }
        if (opts.endpointUrl !== undefined) {
          params.endpointUrl = opts.endpointUrl.trim() || null;
        }
      }
      const resp = await orchestrationRequest("usage.pricing_refresh", params);
      if (!isCurrent()) return false;
      if (!resp.ok) {
        set({ error: resp.error?.messageKey ?? "Pricing refresh failed" });
        return false;
      }
      await get().fetchUsageSummary();
      return isCurrent();
    },
  };
}
