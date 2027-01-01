import type { UsageDailyBucket, UsageSummaryReport } from "./ipc";
import { validMessagesCoverage } from "./usageMessages";
import { fields } from "./workerOperation";

export interface UsageCalendar {
  days: number | null;
  zone: string;
  source: string | null;
  startDate: string | null;
  endDate: string;
  fromMs: number | null;
  toMs: number;
}

export interface DispatchAttribution {
  generation: string;
  linkedRecords: number;
  linkedTokens: number;
  unassignedRecords: number;
  unassignedTokens: number;
  disputedRecords: number;
  disputedTokens: number;
}

interface Query {
  dispatchAttribution?: boolean;
  generation?: string;
  calendarDays: number | null;
  timezoneName: string;
  source?: string;
}

const count = (x: unknown): x is number => typeof x === "number" && Number.isSafeInteger(x) && x >= 0;
const amount = (x: unknown): x is string => typeof x === "string" && /^(0|[1-9][0-9]{0,38})$/.test(x)
  && BigInt(x) <= (1n << 128n) - 1n;
const validDate = (s: string) => typeof s === "string" && /^\d{4}-\d\d-\d\d$/.test(s)
  && Number.isFinite(Date.parse(s)) && new Date(s).toISOString().slice(0, 10) === s;

function matchesAmount(nano: unknown, display: unknown) {
  if (!amount(nano) || typeof display !== "string") return false;
  const rounded = (BigInt(nano) + 50000n) / 100000n;
  return display === String(rounded / 10000n) + "." + String(rounded % 10000n).padStart(4, "0");
}

// Interpret ISO date labels as calendar coordinates. They are never used as
// UTC range endpoints or to infer elapsed hours in a local day.
export function shiftDate(day: string, offset: number) {
  const date = new Date(day);
  date.setUTCDate(date.getUTCDate() + offset);
  return date.toISOString().slice(0, 10);
}

function localDate(ms: number, zone: string) {
  const parts = new Intl.DateTimeFormat("en", {
    timeZone: zone, year: "numeric", month: "2-digit", day: "2-digit",
  }).formatToParts(new Date(ms));
  return ["year", "month", "day"].map((key) => parts.find((p) => p.type === key)?.value).join("-");
}

function validWindow(value: UsageCalendar | undefined, query: Query) {
  if (!value || !fields(value, 7) || value.days !== query.calendarDays || value.zone !== query.timezoneName
    || value.source !== (query.source ?? null) || !validDate(value.endDate)
    || !count(value.toMs) || localDate(value.toMs, value.zone) !== value.endDate) return false;
  if (value.days === null) return value.startDate === null && value.fromMs === null;
  return [7, 30, 92].includes(value.days) && count(value.fromMs) && value.fromMs <= value.toMs
    && value.startDate === shiftDate(value.endDate, 1 - value.days)
    && localDate(value.fromMs, value.zone) === value.startDate
    && localDate(value.fromMs - 1, value.zone) !== value.startDate;
}

function totals(item: UsageDailyBucket) {
  const { nonCachedInput: input, cacheRead: read, cacheWrite: write, output, reasoning, totalTokens: total } = item;
  return [input, read, write, output, reasoning, total].every(count)
    && input + read + write + output === total && reasoning <= output;
}

function matchesDispatchTotals(value: DispatchAttribution | undefined, query: Query, records: number, tokens: number) {
  if (!query.dispatchAttribution) return value === undefined;
  if (!value || !fields(value, 7) || !query.generation || value.generation !== query.generation) return false;
  const groups = [
    [value.linkedRecords, value.linkedTokens],
    [value.unassignedRecords, value.unassignedTokens],
    [value.disputedRecords, value.disputedTokens],
  ];
  return groups.every(([n, t]) => count(n) && count(t) && (n > 0 || t === 0))
    && value.linkedRecords + value.unassignedRecords + value.disputedRecords === records
    && value.linkedTokens + value.unassignedTokens + value.disputedTokens === tokens;
}

// Old counter rows can retain a disputed link. The report does not split
// baselines and conflicts by link status, so bound the ordinary unassigned
// records instead of assigning every excluded row to one group.
export function pendingUsage(report: UsageSummaryReport) {
  const attribution = report.dispatchAttribution;
  if (!attribution) return "none";
  const { unassignedRecords, unassignedTokens, disputedRecords, disputedTokens } = attribution;
  const excluded = (report.codexBaselines ?? 0) + (report.codexConflicts ?? 0);
  const increments = report.codexSnapshots ?? 0;
  if (!excluded && !increments) return unassignedRecords ? "ordinary" : "none";

  // Every anonymous increment is positive and unassigned. If no ordinary
  // Codex row remains, all Codex tokens must belong to these increments.
  const codex = report.bySource.find((row) => row.source === "codex_jsonl");
  const incrementLimit = increments ? codex?.totalTokens ?? 0 : 0;
  const incrementMinimum = codex?.records === excluded + increments ? incrementLimit : increments;
  if (unassignedTokens < incrementMinimum) return "invalid";

  // A group with tokens beyond the increments needs an ordinary row.
  // Excluded rows use one record each but cannot account for any token.
  const remaining = unassignedRecords - increments;
  const minimum = Math.max(remaining - excluded, Number(unassignedTokens > incrementLimit));
  const maximum = Math.min(remaining, remaining + disputedRecords - excluded - Number(disputedTokens > 0));
  if (minimum > maximum) return "invalid";
  if (!maximum) return "none";
  return minimum ? "mixed" : "uncertain";
}

function matchesCacheWrites(report: UsageSummaryReport, records: number) {
  const { totalCacheWrite: total, totalCacheWriteOneHour: hour,
    totalCacheWriteUnclassified: unknown, cacheWriteConflictRecords: conflicts,
    cacheWritePriceGapRecords: gaps } = report;
  if (!count(total) || !count(hour) || hour > total) return false;
  // Old profiles did not distinguish a total from an explicit five-minute count.
  if (unknown === undefined && conflicts === undefined) return gaps === undefined;
  if (!count(unknown) || !count(conflicts) || unknown > total - hour || conflicts > unknown) return false;
  if (gaps !== undefined && (!count(gaps) || gaps > report.pricingGapCount || gaps > unknown
    || gaps + (report.estimatedRecords ?? 0) > records)) return false;
  return Math.max(Number(unknown > 0), conflicts, gaps ?? 0) + Number(total > unknown) <= records;
}

function verify(report: UsageSummaryReport, query: Query) {
  const { byModel, bySource, dailyBuckets, calendar } = report;
  if (!calendar || !validWindow(calendar, query)
    || !Array.isArray(byModel) || !Array.isArray(bySource) || !Array.isArray(dailyBuckets)
    || typeof report.pricingStale !== "boolean" || typeof report.pricingUnverified !== "boolean"
    || typeof report.pricingVersion !== "string" || report.pricingVersion.length === 0
    || !matchesAmount(report.knownEstimatedNanoUsd, report.knownEstimatedDisplayUsd)
    || !matchesAmount(report.knownReportedNanoUsd, report.knownReportedDisplayUsd)) return false;

  let records = 0;
  let sourceTokens = 0;
  const keys = new Set<string>();
  for (const row of bySource) {
    if (!count(row.records) || !row.records || !count(row.totalTokens) || typeof row.source !== "string"
      || !row.source || keys.has(row.source) || (query.source && row.source !== query.source)) return false;
    keys.add(row.source);
    records += row.records;
    sourceTokens += row.totalTokens;
  }
  if (report.messagesCoverage !== undefined
    && !validMessagesCoverage(report.messagesCoverage, bySource.find((row) => row.source === "claude_jsonl")?.records ?? 0)) {
    return false;
  }
  if (report.messagesCoverage?.thinkingConflicts === records && report.totalReasoning !== 0) return false;
  // An unmatched service is classified before a missing cache duration.
  // Neither can contribute to known estimates, even when the stored amount is zero.
  const serviceGaps = report.messagesPriceGapRecords;
  if (serviceGaps !== undefined && !count(serviceGaps)) return false;
  const { codexBaselines: base, codexConflicts: conflicts } = report;
  const snapshots = report.codexSnapshots;
  const responseGaps = report.responsesPriceGapRecords;
  const codex = bySource.find((row) => row.source === "codex_jsonl");
  if (responseGaps !== undefined && (!count(responseGaps)
    || responseGaps > (codex?.records ?? 0))) return false;
  if (snapshots !== undefined && !count(snapshots)) return false;
  if (base !== undefined || conflicts !== undefined || snapshots !== undefined) {
    if (!count(base) || !count(conflicts) || conflicts > report.ambiguousCount) return false;
    const excluded = base + conflicts;
    const unpriced = excluded + (snapshots ?? 0);
    if (unpriced + (responseGaps ?? 0) > (codex?.records ?? 0)
      || (excluded === codex?.records && codex.totalTokens !== 0)
      || (snapshots ?? 0) > (codex?.totalTokens ?? 0)
      || unpriced + (report.reportedRecords ?? 0) > records
      || unpriced + (report.fallbackRecords ?? 0) > records) return false;
  }
  const missing = (serviceGaps ?? 0) + (responseGaps ?? 0) + (report.cacheWritePriceGapRecords ?? 0)
    + (base ?? 0) + (conflicts ?? 0) + (snapshots ?? 0);
  const counters = [report.estimatedRecords, report.reportedRecords, report.fallbackRecords,
    report.ambiguousCount, report.advisorRecordCount, report.pricingGapCount];
  if (!count(records) || !count(report.totalTokens) || sourceTokens !== report.totalTokens
    || !matchesDispatchTotals(report.dispatchAttribution, query, records, sourceTokens)
    || pendingUsage(report) === "invalid"
    || !counters.every((n) => count(n) && n <= records)
    || !matchesCacheWrites(report, records)
    || missing > report.pricingGapCount || missing + (report.estimatedRecords ?? 0) > records
    || (!report.reportedRecords && report.knownReportedNanoUsd !== "0")
    || (!report.estimatedRecords && report.knownEstimatedNanoUsd !== "0")
    || (report.estimatedRecords ?? 0) + report.pricingGapCount < records) return false;

  keys.clear();
  let modelTokens = 0;
  let estimates = 0n;
  let items = 0;
  let gaps = 0;
  for (const row of byModel) {
    if (typeof row.model !== "string" || !row.model || keys.has(row.model)
      || !count(row.records) || row.records < 1 || !count(row.totalTokens)
      || !count(row.pricingGaps) || row.pricingGaps > row.records
      || !row.estimatedNanoUsd || !matchesAmount(row.estimatedNanoUsd, row.estimatedDisplayUsd)) return false;
    keys.add(row.model);
    items += row.records;
    modelTokens += row.totalTokens;
    gaps += row.pricingGaps;
    estimates += BigInt(row.estimatedNanoUsd);
  }
  if (modelTokens !== sourceTokens || items !== records || gaps !== report.pricingGapCount
    || estimates.toString() !== report.knownEstimatedNanoUsd) return false;

  let last = "";
  let charges = 0n;
  const sums = [0, 0, 0, 0, 0, 0];
  for (const day of dailyBuckets) {
    if (!validDate(day.date) || day.date <= last || (calendar.startDate && day.date < calendar.startDate)
      || day.date > calendar.endDate || !totals(day) || !amount(day.estimatedNanoUsd)) return false;
    last = day.date;
    charges += BigInt(day.estimatedNanoUsd);
    [day.nonCachedInput, day.cacheRead, day.cacheWrite, day.output, day.reasoning, day.totalTokens]
      .forEach((n, index) => { sums[index] += n; });
  }
  return dailyBuckets.length <= records && !!dailyBuckets.length === !!records && estimates === charges
    && [report.totalNonCachedInput, report.totalCacheRead, report.totalCacheWrite, report.totalOutput,
      report.totalReasoning, report.totalTokens].every((n, index) => count(n) && sums[index] === n);
}

export function verifiedUsage(report: UsageSummaryReport, query: Query) {
  try { return verify(report, query); } catch { return false; }
}

export function ledgerWeek(summary: UsageSummaryReport) {
  const byDay = new Map(summary.dailyBuckets.map((row) => [row.date, row.totalTokens]));
  const end = summary.calendar?.endDate ?? localDate(Date.now(), Intl.DateTimeFormat().resolvedOptions().timeZone);
  return Array.from({ length: 7 }, (_, index) => {
    const day = shiftDate(end, index - 6);
    return { date: new Date(day), count: byDay.get(day) ?? null };
  });
}
