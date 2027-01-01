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

const mismatchSeen = new WeakSet<object>();
const invalidRateSeen = new WeakSet<object>();
const extraStatementSeen = new WeakSet<object>();
const changedWindow = new WeakSet<object>();
const reachedNinthPage = new WeakSet<object>();
const pausedHistory = new WeakMap<object, (() => void) | null>();

function windowFixture(args: Record<string, unknown>, generation: string, owner: object) {
  const extended = new URLSearchParams(location.search).get("billingWindow") === "extended";
  const long = extended && new URLSearchParams(location.search).get("billingRecheck") === "long";
  const length = long ? 97 : extended ? 49 : 13;
  const end = { watermark: String(length), offset: length - 1 };
  const cursor = args.cursor as typeof end | null;
  if (cursor !== null && (cursor?.watermark !== end.watermark || !Number.isInteger(cursor.offset)
    || cursor.offset < 12 || cursor.offset > end.offset || cursor.offset % 12 !== 0)) throw new Error();
  const items = Array.from({ length }, (_, i) => {
    const amount = i === end.offset ? "500000000" : "250000000";
    return {
      provider: "claude-code", accountAlias: "1234567890abcdef", receiptId: "sample-receipt-" + (i + 1),
      revision: "1", cycleStartMs: 1796083200000, cycleEndMs: 1798761600000, meteredAtMs: 1796169600000,
      currency: "USD", grossNano: amount, discountNano: "0", coveredNano: null, planId: null, totalNano: amount,
      budgetNano: amount, held: i === end.offset, ceiling: null, settlement: null,
    };
  });
  if (!long && extended && args.review === "settlementExtendedV1" && cursor?.offset === end.offset) {
    return { generation, review: args.review, end, items };
  }
  if (!extended && args.review === "settlementWindowV1" && cursor) {
    const changed = !changedWindow.has(owner);
    changedWindow.add(owner);
    if (new URLSearchParams(location.search).get("billingRecheck") === "account") {
      if (changed) items[0].accountAlias = "fedcba0987654321";
      else items[12].held = false;
      return { generation, review: args.review, end, items };
    }
    return { generation, review: args.review, end: changed ? { ...end, watermark: "14" } : end, items };
  }
  if (args.review !== "settlementV1") throw new Error("Unexpected statement window review");
  const start = cursor?.offset ?? 0;
  if (long) {
    if (start === 0) reachedNinthPage.delete(owner);
    if (start === 96) reachedNinthPage.add(owner);
    if (start === 84 && reachedNinthPage.has(owner)) items[start].accountAlias = "fedcba0987654321";
  }
  return { generation, review: args.review, items: items.slice(start, start + 12),
    next: start === end.offset ? null : { ...end, offset: start + 12 }, unavailable: 0 };
}

export function billingHistoryFixture(args: Record<string, unknown>, generation: string, owner: object) {
  if (!usagePricingFixture() || args.generation !== generation) {
    throw new Error("Billing history unavailable in preview");
  }
  // Reopening releases a previously hidden read without a timing race.
  if (new URLSearchParams(location.search).get("pauseHistory") === "1") {
    if (!pausedHistory.has(owner)) {
      return new Promise<never>((_, reject) => {
        pausedHistory.set(owner, () => reject(new Error("Superseded history")));
      });
    }
    pausedHistory.get(owner)?.();
    pausedHistory.set(owner, null);
  }
  if (["changed", "extended"].includes(new URLSearchParams(location.search).get("billingWindow") ?? "")) {
    return windowFixture(args, generation, owner);
  }
  if (args.review !== undefined && args.review !== "settlementV1") throw new Error("Unknown review");
  const reviewed = args.review === "settlementV1";
  const header = reviewed ? { generation, review: "settlementV1" } : { generation };
  const cursor = args.cursor as { watermark: string; offset: number } | null;
  if (cursor !== null) {
    if (cursor?.offset !== 12 || cursor.watermark !== "13") throw new Error("Invalid cursor");
    // A cursor at 12 of at most 13 statements cannot return two more rows.
    const extra = reviewed && new URLSearchParams(location.search).get("billingHistory") === "overflow"
      && !extraStatementSeen.has(owner);
    if (extra) extraStatementSeen.add(owner);
    return { ...header, next: null, unavailable: extra ? 2 : 1, items: [] };
  }
  const mismatch = new URLSearchParams(location.search).get("currencyMismatch") === "1" && !mismatchSeen.has(owner);
  if (mismatch) mismatchSeen.add(owner);
  const invalid = reviewed && new URLSearchParams(location.search).get("settlement") === "invalid"
    && !invalidRateSeen.has(owner);
  if (invalid) invalidRateSeen.add(owner);
  return {
    ...header, next: { watermark: "13", offset: 12 }, unavailable: 11,
    items: [{
      provider: "claude-code", accountAlias: "1234567890abcdef", receiptId: "qa-preview-eur", revision: "2",
      cycleStartMs: 1796083200000, cycleEndMs: 1798761600000, meteredAtMs: 1796169600000,
      currency: mismatch ? "ZZZ" : "EUR", grossNano: "2500000000", discountNano: "500000000",
      coveredNano: "750000000", planId: "preview-plan", totalNano: "1250000000",
      budgetNano: "1375000000", held: true,
      ceiling: { totalNanoUsd: "1200000000", breached: true },
      ...(reviewed ? {
        receiptId: "qa-preview-kwd", currency: "KWD", grossNano: "2500000001", discountNano: "500000001",
        budgetNano: "4062500000", settlement: {
          effectiveAtMs: 1796083200000, usdNumerator: invalid ? "12" : "13", sourceDenominator: "4",
          grossNanoUsd: "8125000004", grossRoundedUp: true, netRoundedUp: false,
        },
      } : {}),
    }],
  };
}

export function documentHistoryFixture(args: Record<string, unknown>, generation: string) {
  if (new URLSearchParams(window.location.search).get("fleetFixture") !== "run-tools"
    || args.generation !== generation || args.taskId !== "T-141") throw new Error("History unavailable");
  return {
    generation, taskId: args.taskId, readOnly: true, more: false,
    items: ["staged", "published_unrecorded", "restored", "ready", "unknown"].map((state, i) => ({
      id: "12345678-1234-4123-8123-12345678901" + i, createdAtMs: 1796000000000 - i,
      path: "notes/preview-" + i + ".md", state, review: i < 2 ? ["b", "a"][i].repeat(64) : null,
    })),
  };
}

const malformedCalendarSeen = new WeakSet<object>();

// The first Codex response normally changes the selected source. The disputed
// case keeps the source and all totals intact, moving one token between groups.
export function calendarFixture(params: Record<string, unknown>, state: { calendarRead?: boolean }): UsageSummaryReport {
  const requested = typeof params.source === "string" ? params.source : null;
  const days = typeof params.calendarDays === "number" ? params.calendarDays : null;
  const now = new Date();
  const first = new Date(now.getFullYear(), now.getMonth(), now.getDate() - (days ?? 1) + 1);
  const iso = (date: Date) => [date.getFullYear(), date.getMonth() + 1, date.getDate()]
    .map((n) => String(n).padStart(2, "0")).join("-");
  const stale = requested === "codex_jsonl" && !state.calendarRead;
  if (stale) state.calendarRead = true;
  const responseGap = requested === "codex_jsonl"
    && new URLSearchParams(window.location.search).get("servicePrice") === "responses";
  const empty = requested === "codex_jsonl" && !responseGap;
  const serviceGap = requested === "claude_jsonl"
    && new URLSearchParams(window.location.search).get("servicePrice") === "gap";
  const priced = !empty && requested !== "realtime_provisional" && !serviceGap && !responseGap;
  const source = requested ?? "claude_jsonl";
  const nano = priced ? "640000000" : "0";
  const usd = priced ? "0.6400" : "0.0000";
  const attribution = params.dispatchAttribution === true && typeof params.generation === "string";
  const mixed = attribution && priced;
  const records = mixed ? 3 : 1;
  const invalid = attribution && requested === "claude_jsonl" && !malformedCalendarSeen.has(state)
    && new URLSearchParams(window.location.search).get("attribution") === "bad";
  if (invalid) malformedCalendarSeen.add(state);
  const codex = new URLSearchParams(location.search).get("codexUsage");
  const disputed = codex === "disputed" && attribution;
  return {
    ...(source === "claude_jsonl" ? { messagesCoverage: {
      standardTier: 0, priorityTier: 1, batchTier: 0, tierConflicts: mixed ? 1 : 0,
      standardSpeed: 0, fastSpeed: 1, speedConflicts: 0,
      thinkingReports: 1, thinkingConflicts: mixed ? 1 : 0,
    } } : {}),
    ...(attribution ? { dispatchAttribution: {
      generation: String(params.generation),
      linkedRecords: empty ? 0 : 1, linkedTokens: empty ? 0 : mixed ? 27_300 : 47_900,
      unassignedRecords: Number(mixed), unassignedTokens: mixed ? 12_000 : 0,
      disputedRecords: Number(mixed), disputedTokens: invalid ? 8_601 : mixed ? 8_600 : 0,
    } } : {}),
    calendar: { days, zone: String(params.timezoneName), source: stale && !disputed ? "claude_jsonl" : requested,
      startDate: days ? iso(first) : null, endDate: iso(now), fromMs: days ? first.getTime() : null, toMs: now.getTime() },
    timezoneOffsetMinutes: -now.getTimezoneOffset(),
    pricingVersion: "calendar-example",
    pricingStale: false, pricingUnverified: false,
    totalNonCachedInput: empty ? 0 : 27300, totalCacheRead: empty ? 0 : 12000,
    totalCacheWrite: empty ? 0 : 3800, totalCacheWriteOneHour: priced || serviceGap ? 900 : 0,
    totalCacheWriteUnclassified: mixed ? 300 : empty || priced || serviceGap ? 0 : 3800,
    cacheWriteConflictRecords: mixed ? 1 : 0,
    cacheWritePriceGapRecords: !priced && !empty && !serviceGap && !responseGap ? 1 : 0,
    responsesPriceGapRecords: Number(responseGap),
    messagesPriceGapRecords: Number(serviceGap),
    totalOutput: empty ? 0 : 4800, totalReasoning: empty ? 0 : 700, totalTokens: empty ? 0 : 47900,
    estimatedRecords: priced ? records : 0, reportedRecords: priced ? records : 0, fallbackRecords: Number(priced),
    knownEstimatedNanoUsd: nano, knownEstimatedDisplayUsd: usd,
    knownReportedNanoUsd: "0", knownReportedDisplayUsd: "0.0000",
    pricingGapCount: !empty && !priced ? 1 : 0, ambiguousCount: 0, advisorRecordCount: 0,
    dailyBuckets: empty ? [] : [{
      date: iso(now), nonCachedInput: 27300, cacheRead: 12000, cacheWrite: 3800,
      output: 4800, reasoning: 700, totalTokens: 47900, estimatedNanoUsd: nano,
    }],
    byModel: empty ? [] : [{
      model: responseGap ? "codex-example" : priced || serviceGap ? "claude-sonnet-4" : "acp-example",
      records, totalTokens: 47900,
      estimatedNanoUsd: nano, estimatedDisplayUsd: usd, pricingGaps: priced ? 0 : 1,
    }],
    bySource: empty ? [] : [{ source, records, totalTokens: 47900 }],
    ...(requested === "codex_jsonl" && (codex === "response" || codex === "counters" || codex === "anonymous" || codex === "disputed")
      ? codexResponseFixture(iso(now), attribution ? String(params.generation) : null, codex, stale) : {}),
  };
}

// One confirmed response. Cache reads and writes consume input, and the
// reasoning count already belongs to the ten output tokens.
function codexResponseFixture(date: string, generation: string | null, mode: string, firstRead: boolean): Partial<UsageSummaryReport> {
  const disputedRecords = mode === "disputed" ? 2 : 0;
  const disputedTokens = Number(mode === "disputed" && firstRead);
  const gaps = mode === "counters" || mode === "disputed";
  const records = gaps ? 3 : 1;
  return {
    ...(mode === "anonymous" ? { codexBaselines: 0, codexConflicts: 0, codexSnapshots: 1 } : {}),
    ...(gaps ? { codexBaselines: 1, codexConflicts: 1, ambiguousCount: 1 } : {}),
    totalNonCachedInput: 0, totalCacheRead: 40, totalCacheWrite: 60, totalCacheWriteUnclassified: 60,
    totalOutput: 10, totalReasoning: 5, totalTokens: 110, pricingGapCount: records,
    dailyBuckets: [{
      date, nonCachedInput: 0, cacheRead: 40, cacheWrite: 60,
      output: 10, reasoning: 5, totalTokens: 110, estimatedNanoUsd: "0",
    }],
    byModel: [{
      model: "gpt-5-codex", records, totalTokens: 110,
      estimatedNanoUsd: "0", estimatedDisplayUsd: "0.0000", pricingGaps: records,
    }],
    bySource: [{ source: "codex_jsonl", records, totalTokens: 110 }],
    ...(generation ? { dispatchAttribution: {
      generation, linkedRecords: 0, linkedTokens: 0,
      unassignedRecords: records - disputedRecords, unassignedTokens: 110 - disputedTokens,
      disputedRecords, disputedTokens,
    } } : {}),
  };
}
