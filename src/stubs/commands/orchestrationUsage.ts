import type { UsageSummaryReport } from "../../lib/orchestration/ipc";

export function usagePricingFixture() {
  return new URLSearchParams(window.location.search).get("fleetFixture") === "usage-pricing";
}

/** Deterministic preview projections, not provider-verified billing evidence. */
export function usageSummaryFixture(params: Record<string, unknown>): UsageSummaryReport {
  const source = typeof params.source === "string" ? params.source : "all";
  const totalIn = source === "codex_jsonl" ? 10_000 : 27_300;
  const totalOut = source === "codex_jsonl" ? 2_000 : 4_800;
  const totalTokens = totalIn + 12_000 + 3_800 + totalOut;
  const unverified = usagePricingFixture();
  return {
    timezoneOffsetMinutes: Number(params.timezoneOffsetMinutes ?? 0),
    pricingVersion: unverified ? "qa-unverified-price" : "taomni-builtin-2026-12-25",
    pricingStale: false,
    pricingUnverified: unverified,
    totalNonCachedInput: totalIn,
    totalCacheRead: 12_000,
    totalCacheWrite: 3_800,
    totalOutput: totalOut,
    totalReasoning: 0,
    totalTokens,
    knownEstimatedNanoUsd: "640000000",
    knownEstimatedDisplayUsd: "0.6400",
    knownReportedNanoUsd: unverified ? "600000000" : "0",
    knownReportedDisplayUsd: unverified ? "0.6000" : "0.0000",
    pricingGapCount: unverified ? 1 : 0,
    ambiguousCount: 0,
    advisorRecordCount: 0,
    dailyBuckets: [],
    byModel: [{
      model: source === "codex_jsonl" ? "gpt-5-codex" : "claude-sonnet-4",
      records: 1,
      totalTokens,
      estimatedNanoUsd: "640000000",
      estimatedDisplayUsd: "0.6400",
      pricingGaps: unverified ? 1 : 0,
    }],
    bySource: [{ source, records: 1, totalTokens }],
  };
}
