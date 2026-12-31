import { orchestrationRequest, type UsageSummaryReport } from "../lib/orchestration/ipc";
import { verifiedUsage } from "../lib/orchestration/usageCalendar";
import { useVaultStore } from "./vaultStore";
import { mayReviewAttribution, observeLedger, showingUsage, type LedgerContext, type WatchLedger } from "./usageLedgerContext";

export type UsageRange = "7d" | "30d" | "92d" | "all";

interface UsageState {
  usageSummary: UsageSummaryReport | null;
  usageAttributionEpoch: number | null;
  usageReviewRevision: number;
  usageRange: UsageRange;
  usageSource: string;
  usageLoading: boolean;
  usageFailed: boolean;
}

export interface UsageSummaryActions extends UsageState {
  fetchUsageSummary: (range?: UsageRange, source?: string, revision?: number) => Promise<UsageSummaryReport | null>;
}

type Context = UsageSummaryActions & LedgerContext;

let usageSummaryVersion = 0;
export function invalidateUsageRequests() {
  ++usageSummaryVersion;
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
  subscribe: WatchLedger,
): Pick<UsageSummaryActions, "fetchUsageSummary" | "usageReviewRevision"> {
  const unsubscribe = observeLedger(subscribe, () => {
    invalidateUsageRequests();
    const state = get();
    set({ ...clearPrivateUsage(state), usageLoading: false, usageReviewRevision: state.usageReviewRevision + 1 });
  }, ["usage-ledger", "usage.calendar", "usage.dispatchAttribution"]);
  import.meta.hot?.dispose(unsubscribe);

  return {
    usageReviewRevision: 0,
    fetchUsageSummary: async (range, source, revision) => {
      const state = get();
      if (!state.connected || (revision !== undefined && (revision !== state.usageReviewRevision
        || !showingUsage(state) || !state.capabilities.includes("usage-ledger")))) return null;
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
      if (version !== usageSummaryVersion) return null;
      const attribution = mayReviewAttribution(state);
      const query = { timezoneName: Intl.DateTimeFormat().resolvedOptions().timeZone, calendarDays: days, ...sourceParam,
        ...(attribution ? { dispatchAttribution: true, generation: state.generation } : {}) };
      const params = named ? query : {
        timezoneOffsetMinutes: -new Date().getTimezoneOffset(), ...sourceParam,
        ...(days === null ? {} : { fromMs: Date.now() - days * 86_400_000 }),
      };
      const requestId = "usage-summary-" + crypto.randomUUID();
      const resp = await orchestrationRequest<UsageSummaryReport>("usage.summary", params, requestId);
      if (version !== usageSummaryVersion || state.generation !== get().generation || !get().connected) return null;
      if (attribution && (!mayReviewAttribution(get()) || useVaultStore.getState().securityEpoch !== vault.securityEpoch)) {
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
      return version === usageSummaryVersion ? resp.result : null;
    },
  };
}
