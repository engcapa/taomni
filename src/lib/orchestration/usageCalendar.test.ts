import { afterEach, expect, it } from "vitest";
import { calendarFixture } from "../../stubs/commands/orchestrationUsage";
import { pendingUsage, verifiedUsage } from "./usageCalendar";

const original = window.location.href;
const query = {
  timezoneName: Intl.DateTimeFormat().resolvedOptions().timeZone, calendarDays: 7,
  source: "codex_jsonl", dispatchAttribution: true, generation: "g",
};

afterEach(() => {
  window.history.replaceState({}, "", original);
});

function counters() {
  window.history.replaceState({}, "", "/?fleetFixture=usage-calendar&codexUsage=counters");
  return calendarFixture(query, { calendarRead: true });
}

it("allows historical zero-token counters in either unresolved group without inventing a dispatch", () => {
  const report = counters();
  for (const [unassignedRecords, unassignedTokens] of [[1, 110], [2, 110], [3, 110], [2, 0], [1, 0], [0, 0]]) {
    const dispatchAttribution = {
      ...report.dispatchAttribution!, unassignedRecords, unassignedTokens,
      disputedRecords: 3 - unassignedRecords, disputedTokens: 110 - unassignedTokens,
    };
    expect(verifiedUsage({ ...report, dispatchAttribution }, query)).toBe(true);
    expect(pendingUsage({ ...report, dispatchAttribution })).toBe(unassignedTokens ? "mixed" : "none");
  }
});

it("rejects a token shifted to counters even when dispatch and source totals still balance", () => {
  const report = counters();
  for (const groups of [
    { linkedRecords: 1, linkedTokens: 109, unassignedRecords: 2, unassignedTokens: 1 },
    { disputedRecords: 2, disputedTokens: 1, unassignedRecords: 1, unassignedTokens: 109 },
    { disputedRecords: 1, disputedTokens: 109, unassignedRecords: 2, unassignedTokens: 1 },
  ]) {
    const dispatchAttribution = { ...report.dispatchAttribution!, ...groups };
    expect(verifiedUsage({ ...report, dispatchAttribution }, query)).toBe(false);
  }
});

it("keeps at least one unassigned token per anonymous increment beside ordinary Codex records", () => {
  const report = { ...counters(), codexBaselines: 0, codexConflicts: 0, codexSnapshots: 2, ambiguousCount: 0 };
  for (const tokens of [0, 1, 2, 110]) {
    const dispatchAttribution = { ...report.dispatchAttribution!, linkedRecords: 1, linkedTokens: 110 - tokens,
      unassignedRecords: 2, unassignedTokens: tokens };
    expect(verifiedUsage({ ...report, dispatchAttribution }, query)).toBe(tokens >= 2);
  }
});

it("retains all anonymous Codex tokens in an all-source report when the other source is linked", () => {
  const report = counters();
  const all = { ...query, source: undefined };
  report.calendar!.source = null;
  report.codexSnapshots = 1;
  report.codexBaselines = 0;
  report.bySource = [
    { source: "codex_jsonl", records: 2, totalTokens: 80 },
    { source: "realtime_provisional", records: 1, totalTokens: 30 },
  ];
  const dispatchAttribution = { ...report.dispatchAttribution!, linkedRecords: 1, linkedTokens: 30,
    unassignedRecords: 2, unassignedTokens: 80 };
  expect(verifiedUsage({ ...report, dispatchAttribution }, all)).toBe(true);
  expect(pendingUsage({ ...report, dispatchAttribution })).toBe("none");
  expect(verifiedUsage({ ...report, dispatchAttribution: {
    ...dispatchAttribution, linkedTokens: 31, unassignedTokens: 79,
  } }, all)).toBe(false);
  const disputed = { ...report.dispatchAttribution!, unassignedRecords: 2, disputedRecords: 1 };
  expect(verifiedUsage({ ...report, dispatchAttribution: disputed }, all)).toBe(true);
  expect(pendingUsage({ ...report, dispatchAttribution: disputed })).toBe("mixed");
});

it("validates increment counts without private attribution and preserves older calendars", () => {
  const report = counters();
  const publicQuery = { ...query, dispatchAttribution: false };
  report.dispatchAttribution = undefined;
  expect(verifiedUsage(report, publicQuery)).toBe(true);
  expect(pendingUsage(report)).toBe("none");
  report.codexBaselines = report.codexConflicts = 0;
  report.codexSnapshots = 2;
  report.calendar!.source = null;
  report.bySource = [
    { source: "codex_jsonl", records: 2, totalTokens: 1 },
    { source: "realtime_provisional", records: 1, totalTokens: 109 },
  ];
  const all = { ...publicQuery, source: undefined };
  expect(verifiedUsage(report, all)).toBe(false);
  report.codexSnapshots = report.codexBaselines = report.codexConflicts = undefined;
  expect(verifiedUsage(report, all)).toBe(true);
});

it("never counts discarded counters or anonymous increments among fallback rates", () => {
  const report = counters();
  expect(verifiedUsage({ ...report, fallbackRecords: 1 }, query)).toBe(true);
  expect(verifiedUsage({ ...report, fallbackRecords: 2 }, query)).toBe(false);
  expect(verifiedUsage({ ...report, codexSnapshots: 1, fallbackRecords: 1 }, query)).toBe(false);
});
