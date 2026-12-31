import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { ledgerWeek, verifiedUsage } from "../../../lib/orchestration/usageCalendar";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { calendarFixture } from "../../../stubs/commands/orchestrationUsage";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const originalUrl = window.location.href;
const originalLocale = getLocale();
const query = { timezoneName: Intl.DateTimeFormat().resolvedOptions().timeZone, calendarDays: 7 };
const id = (key: string) => screen.getByTestId("usage-" + key);
const select = (value: string) => fireEvent.change(id("source-filter"), { target: { value } });
const sent = () => invoke.mock.calls.flatMap(([command, args]) =>
  command === "orchestration_request" && args.request.command === "usage.summary" ? [args.request] : []);

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=usage-calendar");
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  setLocale("en");
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  setLocale(originalLocale);
  window.history.replaceState({}, "", originalUrl);
});

it("uses one source and time window for the chart, totals and model table, including empty results", async () => {
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-tab-usage"));
  await screen.findByTestId("usage-calendar-window");
  expect(id("calendar-window")).toHaveTextContent(query.timezoneName);
  expect(sent().at(-1).params).toEqual(query);
  expect(id("week")).toHaveTextContent((47900).toLocaleString());
  expect(id("meter-evidence")).toHaveTextContent("1-hour cache writes 900");
  expect(id("cache-lifetimes")).toHaveTextContent("5-minute cache writes " + (2900).toLocaleString());
  expect(id("cache-lifetimes")).toHaveTextContent("Unknown duration 0");
  expect(screen.queryByTestId("usage-cache-price-gap")).toBeNull();
  expect(id("meter-evidence")).toHaveTextContent("Reasoning included in output 700");
  expect(id("total-usd")).toHaveTextContent("$0.6400");
  expect(screen.getByText("Provider reported: $0.0000")).toBeInTheDocument();
  expect(screen.getByRole("columnheader", { name: "Records" })).toBeInTheDocument();
  fireEvent.click(id("range-92d"));
  await screen.findByTestId("usage-calendar-window");
  expect(sent().at(-1).params).toEqual({ ...query, calendarDays: 92 });
  select("codex_jsonl");
  expect(await screen.findByTestId("usage-calendar-error")).toHaveTextContent("could not be verified");
  expect(screen.queryByText("claude-sonnet-4")).toBeNull();
  expect(screen.queryByTestId("usage-calendar-window")).toBeNull();
  expect(id("total-usd")).toHaveTextContent("—");
  fireEvent.click(id("calendar-retry"));
  await screen.findByTestId("usage-calendar-window");
  expect(sent().at(-1).params).toEqual({ ...query, source: "codex_jsonl", calendarDays: 92 });
  expect(screen.getByText("No metered usage")).toBeInTheDocument();
  expect(screen.queryByTestId("usage-meter-evidence")).toBeNull();
  expect(id("week")).not.toHaveTextContent((47900).toLocaleString());
  expect(within(id("week")).getAllByRole("listitem")).toHaveLength(7);
  expect(id("input-tokens")).toHaveTextContent("—");
  expect(screen.getAllByRole("row")).toHaveLength(1);
  select("realtime_provisional");
  await screen.findByText("acp-example");
  expect(id("cache-price-gap")).toHaveTextContent("Missing cache durations prevent a cost estimate. Affected records 1");
  expect(id("cache-price-gap")).toHaveTextContent("Check the original usage breakdown");
  expect(id("total-usd")).toHaveTextContent("—");
  expect(screen.queryByText(/Provider reported:/)).toBeNull();
  expect(screen.queryByText(/Known estimate/)).toBeNull();
  fireEvent.click(id("range-all"));
  await screen.findByTestId("usage-calendar-window");
  expect(sent().at(-1).params).toEqual({ ...query, source: "realtime_provisional", calendarDays: null });
  act(() => setLocale("zh-CN"));
  expect(id("meter-evidence")).toHaveTextContent("输出已含推理 700");
  expect(id("calendar-window")).toHaveTextContent("全部");
  expect(id("cache-price-gap")).toHaveTextContent("有 1 条记录因缺少缓存写入时长而无法估算费用");
  expect(id("cache-lifetimes")).toHaveTextContent("5 分钟缓存写入 0 · 时长未知 " + (3800).toLocaleString());
});

it("does not infer a five-minute count from an old report or an incomplete duration projection", () => {
  const report = calendarFixture(query, {});
  const legacy = { ...report, totalCacheWriteUnclassified: undefined, cacheWriteConflictRecords: undefined,
    cacheWritePriceGapRecords: undefined };
  expect(verifiedUsage(legacy, query)).toBe(true);
  for (const damaged of [
    { totalCacheWriteUnclassified: undefined }, { cacheWriteConflictRecords: undefined },
    { totalCacheWriteUnclassified: 3000 }, { totalCacheWriteUnclassified: 1 },
    { totalCacheWriteUnclassified: -1 }, { totalCacheWriteUnclassified: 0.5 },
    { cacheWriteConflictRecords: 1 }, { cacheWriteConflictRecords: -1 },
    { totalCacheWriteOneHour: 0, totalCacheWriteUnclassified: 3800, cacheWriteConflictRecords: 2 },
  ]) expect(verifiedUsage({ ...report, ...damaged }, query)).toBe(false);
});

it("accepts older duration projections but rejects inflated or inconsistent cost gaps", () => {
  const request = { ...query, source: "realtime_provisional" };
  const report = calendarFixture(request, {});
  expect(verifiedUsage(report, request)).toBe(true);
  expect(verifiedUsage({ ...report, cacheWritePriceGapRecords: undefined }, request)).toBe(true);
  for (const damaged of [
    { cacheWritePriceGapRecords: -1 }, { cacheWritePriceGapRecords: 2 }, { cacheWritePriceGapRecords: 0.5 },
    { estimatedRecords: 1 }, { totalCacheWriteUnclassified: 0 }, { pricingGapCount: 0 },
    { totalCacheWriteUnclassified: undefined, cacheWriteConflictRecords: undefined },
  ]) expect(verifiedUsage({ ...report, ...damaged }, request)).toBe(false);
});

it("rejects shifted endpoints, duplicated dates, invalid amounts and cross-projection totals", () => {
  const report = calendarFixture(query, {});
  expect(verifiedUsage(report, query)).toBe(true);
  const first = report.dailyBuckets[0];
  const model = report.byModel[0];
  const calendar = report.calendar!;
  for (const damaged of [
    { calendar: { ...calendar, zone: "unknown" } },
    { calendar: { ...calendar, days: 30 } },
    { calendar: { ...calendar, fromMs: calendar.fromMs! + 1 } },
    { calendar: { ...calendar, startDate: calendar.endDate } },
    { calendar: { ...calendar, toMs: -1 } },
    { calendar: { ...calendar, source: "wrong" } },
    { dailyBuckets: [first, first] },
    { dailyBuckets: [{ ...first, date: "2020-02-31" }] },
    { dailyBuckets: [{ ...first, output: 4000 }] },
    { dailyBuckets: [{ ...first, estimatedNanoUsd: "0" }] },
    { byModel: [{ ...model, estimatedDisplayUsd: "0.6399" }] },
    { byModel: [{ ...model, totalTokens: Number.MAX_SAFE_INTEGER + 1 }] },
    { bySource: [] }, { totalReasoning: 900 }, { reportedRecords: 3 }, { totalCacheWriteOneHour: 9999 },
    { knownEstimatedNanoUsd: "1e6" }, { knownReportedDisplayUsd: "$0" }, { pricingGapCount: 1 },
  ]) expect(verifiedUsage({ ...report, ...damaged }, query)).toBe(false);
});

it("rejects a foreign receipt and any response after the active generation changes", async () => {
  fleet.setState({ connected: true, capabilities: ["usage.calendar", "usage-ledger"], generation: "g" });
  const report = calendarFixture(query, {});
  invoke.mockResolvedValueOnce({ ok: true, requestId: "someone-else", result: report });
  expect(await fleet.getState().fetchUsageSummary()).toBeNull();
  expect(fleet.getState().usageFailed).toBe(true);
  let complete!: (value: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { complete = resolve; }));
  const request = fleet.getState().fetchUsageSummary();
  await waitFor(() => expect(sent()).toHaveLength(2));
  fleet.setState({ generation: "next" });
  complete({ ok: true, requestId: sent()[1].requestId, result: report });
  expect(await request).toBeNull();
  expect(fleet.getState().usageSummary).toBeNull();
});

it("plots a measured zero independently from an unobserved day across a skipped hour", () => {
  const report = calendarFixture(query, {});
  report.calendar!.endDate = "2024-03-12";
  report.dailyBuckets = [{ ...report.dailyBuckets[0], date: "2024-03-10", totalTokens: 0 }];
  const days = ledgerWeek(report);
  expect(days.map(({ count }) => count)).toEqual([null, null, null, null, 0, null, null]);
  expect(days[4].date.toISOString().slice(0, 10)).toBe("2024-03-10");
});

it("moves one radio at a time without intercepting an IME selection or a modified arrow", async () => {
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-tab-usage"));
  await screen.findByTestId("usage-calendar-window");
  const before = sent().length;
  id("range-7d").focus();
  fireEvent.keyDown(id("range-7d"), { key: "ArrowRight", isComposing: true });
  fireEvent.keyDown(id("range-7d"), { key: "ArrowRight", keyCode: 229 });
  fireEvent.keyDown(id("range-7d"), { key: "ArrowLeft", ctrlKey: true });
  expect(sent()).toHaveLength(before);
  for (const [from, key, to] of [
    ["7d", "ArrowRight", "30d"], ["30d", "End", "all"], ["all", "ArrowDown", "7d"],
    ["7d", "ArrowLeft", "all"], ["all", "Home", "7d"],
  ]) {
    fireEvent.keyDown(id("range-" + from), { key });
    expect(id("range-" + to)).toHaveFocus();
    expect(id("range-" + to)).toHaveAttribute("aria-checked", "true");
    expect(id("range-" + from)).toHaveAttribute("tabindex", "-1");
    await screen.findByTestId("usage-calendar-window");
  }
  expect(sent()).toHaveLength(before + 5);
  expect(screen.getByTestId("fleet-tab-usage")).toHaveAttribute("aria-selected", "true");
});

it("R1341 counts Claude transcript reports once and removes them when leaving that source", async () => {
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-tab-usage"));
  const coverage = await screen.findByTestId("usage-messages-coverage");
  expect(coverage).toHaveTextContent("Standard 0 · Priority 1 · Batch 0 · Unknown 0 · Conflicts 0");
  expect(coverage).toHaveTextContent("Standard 0 · Fast 1 · Unknown 0 · Conflicts 0");
  expect(coverage).toHaveTextContent("Thinking breakdowns · Reported 1 · Unknown 0 · Conflicts 0");
  expect(id("meter-evidence")).toHaveTextContent("Reasoning included in output 700");
  expect(id("week")).toHaveTextContent((47900).toLocaleString());
  act(() => setLocale("zh-CN"));
  expect(coverage).toHaveTextContent("推理词元明细 · 已报告 1 · 未知 0 · 冲突 0");
  select("realtime_provisional");
  await screen.findByText("acp-example");
  expect(screen.queryByTestId("usage-messages-coverage")).toBeNull();
});

it("R1341 validates each transcript population against its source and retains historical reports", () => {
  const report = calendarFixture(query, {});
  const details = report.messagesCoverage!;
  expect(verifiedUsage(report, query)).toBe(true);
  expect(verifiedUsage({ ...report, messagesCoverage: undefined }, query)).toBe(true);
  for (const patch of [
    { standardTier: 1 }, { speedConflicts: 1 }, { thinkingConflicts: 1 },
    { fastSpeed: -1 }, { priorityTier: 0.5 }, { thinkingReports: 2 },
    { batchTier: undefined }, { field: 0 },
  ]) {
    const malformed = { ...details };
    Object.assign(malformed, patch);
    expect(verifiedUsage({ ...report, messagesCoverage: malformed }, query)).toBe(false);
  }
  const other = { ...query, source: "realtime_provisional" };
  expect(verifiedUsage({ ...calendarFixture(other, {}), messagesCoverage: details }, other)).toBe(false);
  expect(verifiedUsage({ ...report, messagesCoverage: { ...details, priorityTier: 0, tierConflicts: 1 } }, query)).toBe(true);
  expect(verifiedUsage({ ...report, messagesCoverage: { ...details, thinkingReports: 0, thinkingConflicts: 1 } }, query)).toBe(false);
});

it("keeps missing service prices separate from missing durations across filters and translations", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=usage-calendar&servicePrice=gap");
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-tab-usage"));
  await screen.findByTestId("usage-calendar-window");
  expect(screen.queryByTestId("usage-service-price-gap")).toBeNull();
  select("claude_jsonl");
  const gap = await screen.findByTestId("usage-service-price-gap");
  expect(gap).toHaveTextContent("No matching service rate. Affected records 1");
  expect(id("total-usd")).toHaveTextContent("—");
  expect(id("cache-lifetimes")).toHaveTextContent("Unknown duration 0");
  expect(screen.queryByTestId("usage-cache-price-gap")).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(gap).toHaveTextContent("请对照签名价表核对服务档位和速度");
  select("realtime_provisional");
  await screen.findByTestId("usage-cache-price-gap");
  expect(screen.queryByTestId("usage-service-price-gap")).toBeNull();
  select("all");
  await waitFor(() => expect(id("total-usd")).toHaveTextContent("$0.6400"));
  expect(screen.queryByTestId("usage-cache-price-gap")).toBeNull();
  expect(screen.queryByTestId("usage-service-price-gap")).toBeNull();
});

it("rejects an inflated, already estimated or doubly classified service gap", () => {
  const request = { ...query, source: "realtime_provisional" };
  const report = calendarFixture(request, {});
  expect(verifiedUsage({ ...report, messagesPriceGapRecords: undefined }, request)).toBe(true);
  for (const messagesPriceGapRecords of [-1, 0.5, 1, 2, null]) {
    expect(verifiedUsage({ ...report, messagesPriceGapRecords } as typeof report, request)).toBe(false);
  }
  const gap = { ...report, messagesPriceGapRecords: 1, cacheWritePriceGapRecords: 0 };
  expect(verifiedUsage(gap, request)).toBe(true);
  expect(verifiedUsage({ ...gap, estimatedRecords: 1 }, request)).toBe(false);
  expect(verifiedUsage({ ...gap, pricingGapCount: 0 }, request)).toBe(false);
});

it("shows only one Codex response after rejecting a stale source and never bills reasoning twice", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=usage-calendar&codexUsage=response");
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-tab-usage"));
  await screen.findByTestId("usage-calendar-window");
  select("codex_jsonl");
  expect(await screen.findByTestId("usage-calendar-error")).toHaveTextContent("could not be verified");
  expect(screen.queryByText("gpt-5-codex")).toBeNull();
  expect(screen.queryByText("claude-sonnet-4")).toBeNull();
  fireEvent.click(id("calendar-retry"));
  await screen.findByText("gpt-5-codex");
  expect(id("week")).toHaveTextContent("110");
  expect(within(id("input-tokens")).getByText("0")).toBeInTheDocument();
  expect(within(id("cached-tokens")).getByText("40")).toBeInTheDocument();
  expect(within(id("cache-write")).getByText("60")).toBeInTheDocument();
  expect(within(id("output-tokens")).getByText("10")).toBeInTheDocument();
  expect(id("cache-lifetimes")).toHaveTextContent("Unknown duration 60");
  expect(id("meter-evidence")).toHaveTextContent("Reasoning included in output 5");
  expect(screen.queryByTestId("usage-messages-coverage")).toBeNull();
  expect(id("total-usd")).toHaveTextContent("—");
  fireEvent.click(id("range-92d"));
  await waitFor(() => expect(sent().at(-1).params).toEqual({ ...query, source: "codex_jsonl", calendarDays: 92 }));
  await screen.findByText("gpt-5-codex");
  expect(id("week")).toHaveTextContent("110");
  select("claude_jsonl");
  await screen.findByText("claude-sonnet-4");
  expect(screen.queryByText("gpt-5-codex")).toBeNull();
  expect(id("cache-lifetimes")).toHaveTextContent("Unknown duration 0");
});

it("explains Codex baselines and conflicts separately, then clears both on a source change", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=usage-calendar&codexUsage=counters");
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-tab-usage"));
  await screen.findByTestId("usage-calendar-window");
  select("codex_jsonl");
  await screen.findByTestId("usage-calendar-error");
  expect(screen.queryByTestId("usage-counter-gaps")).toBeNull();
  fireEvent.click(id("calendar-retry"));
  const gaps = await screen.findByTestId("usage-counter-gaps");
  expect(gaps).toHaveTextContent("Unallocated baselines 1 · Counter conflicts 1");
  expect(gaps).toHaveTextContent("excluded from tokens and costs");
  expect(id("week")).toHaveTextContent("110");
  expect(id("meter-evidence")).toHaveTextContent("Ambiguous records 1");
  expect(id("total-usd")).toHaveTextContent("—");
  act(() => setLocale("zh-CN"));
  expect(gaps).toHaveTextContent("未分配基线 1 条 · 计数冲突 1 条");
  select("claude_jsonl");
  await screen.findByText("claude-sonnet-4");
  expect(screen.queryByTestId("usage-counter-gaps")).toBeNull();
});

it("requires consistent counter evidence within the source, record, link and cost totals", () => {
  window.history.replaceState({}, "", "/?fleetFixture=usage-calendar&codexUsage=counters");
  const params = { ...query, source: "codex_jsonl", generation: "g", dispatchAttribution: true };
  const report = calendarFixture(params, { calendarRead: true });
  expect(verifiedUsage(report, params)).toBe(true);
  expect(verifiedUsage({ ...report, codexBaselines: undefined, codexConflicts: undefined }, params)).toBe(true);
  for (const bad of [
    { codexBaselines: undefined }, { codexConflicts: undefined }, { codexBaselines: null },
    { codexBaselines: -1 }, { codexConflicts: 0.5 }, { codexConflicts: 2 }, { codexBaselines: 2 },
    { estimatedRecords: 2 }, { reportedRecords: 2 }, { ambiguousCount: 0 },
    { dispatchAttribution: { ...report.dispatchAttribution!, linkedRecords: 2, unassignedRecords: 1 } },
  ]) expect(verifiedUsage({ ...report, ...bad } as typeof report, params)).toBe(false);
  expect(verifiedUsage({ ...calendarFixture(query, {}), codexBaselines: 1, codexConflicts: 0 }, query)).toBe(false);
});

it("keeps anonymous Codex increments out of task settlement and clears the label on a new source", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=usage-calendar&codexUsage=anonymous");
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-tab-usage"));
  await screen.findByTestId("usage-calendar-window");
  select("codex_jsonl");
  await screen.findByTestId("usage-calendar-error");
  expect(screen.queryByTestId("usage-codex-snapshots")).toBeNull();
  fireEvent.click(id("calendar-retry"));
  const note = await screen.findByTestId("usage-codex-snapshots");
  expect(note).toHaveTextContent("Anonymous increments 1");
  expect(note).toHaveTextContent("A matching response takes precedence for this turn.");
  expect(note).toHaveTextContent("cannot settle a task");
  expect(screen.queryByTestId("usage-counter-gaps")).toBeNull();
  expect(id("week")).toHaveTextContent("110");
  expect(id("total-usd")).toHaveTextContent("—");
  act(() => setLocale("zh-CN"));
  expect(note).toHaveTextContent("无请求标识的增量 1 条");
  select("claude_jsonl");
  await screen.findByText("claude-sonnet-4");
  expect(screen.queryByTestId("usage-codex-snapshots")).toBeNull();
});

it("does not accept a billed, linked or unbounded anonymous increment", () => {
  window.history.replaceState({}, "", "/?fleetFixture=usage-calendar&codexUsage=anonymous");
  const params = { ...query, source: "codex_jsonl", generation: "g", dispatchAttribution: true };
  const report = calendarFixture(params, { calendarRead: true });
  expect(verifiedUsage(report, params)).toBe(true);
  for (const bad of [
    { codexSnapshots: -1 }, { codexSnapshots: 0.1 }, { codexSnapshots: 2 }, { codexBaselines: undefined },
    { codexConflicts: 1, ambiguousCount: 1 }, { estimatedRecords: 1 }, { reportedRecords: 1 },
    { dispatchAttribution: { ...report.dispatchAttribution!, linkedRecords: 1, unassignedRecords: 0,
      linkedTokens: 110, unassignedTokens: 0 } },
  ]) expect(verifiedUsage({ ...report, ...bad }, params)).toBe(false);
});

it("keeps the response price gap on its original Codex filter and clears it on stale or unrelated pages", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=usage-calendar&servicePrice=responses");
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-tab-usage"));
  await screen.findByTestId("usage-calendar-window");
  select("codex_jsonl");
  await screen.findByTestId("usage-calendar-error");
  expect(screen.queryByTestId("usage-response-price-gap")).toBeNull();
  fireEvent.click(id("calendar-retry"));
  const gap = await screen.findByTestId("usage-response-price-gap");
  expect(gap).toHaveTextContent("Codex log records without a verified response price · 1");
  expect(gap).toHaveTextContent("Open the original account turn");
  expect(id("cache-lifetimes")).toHaveTextContent("Unknown duration 3,800");
  expect(screen.queryByTestId("usage-service-price-gap")).toBeNull();
  expect(screen.queryByTestId("usage-cache-price-gap")).toBeNull();
  expect(id("total-usd")).toHaveTextContent("—");
  act(() => setLocale("zh-CN"));
  expect(gap).toHaveTextContent("请打开原账户的回合明细");
  select("realtime_provisional");
  await screen.findByTestId("usage-cache-price-gap");
  expect(screen.queryByTestId("usage-response-price-gap")).toBeNull();
  select("all");
  await waitFor(() => expect(id("total-usd")).toHaveTextContent("$0.6400"));
  expect(screen.queryByTestId("usage-response-price-gap")).toBeNull();
});

it("checks response gaps against the filtered source, exclusions, known prices and other gap categories", () => {
  window.history.replaceState({}, "", "/?fleetFixture=usage-calendar&servicePrice=responses");
  const request = { ...query, source: "codex_jsonl" };
  const report = calendarFixture(request, { calendarRead: true });
  expect(verifiedUsage(report, request)).toBe(true);
  expect(verifiedUsage({ ...report, responsesPriceGapRecords: undefined }, request)).toBe(true);
  for (const responsesPriceGapRecords of [null, "1", -1, 0.5, 2, Number.NaN]) {
    expect(verifiedUsage({ ...report, responsesPriceGapRecords } as typeof report, request)).toBe(false);
  }
  for (const change of [
    { estimatedRecords: 1 }, { cacheWritePriceGapRecords: 1 }, { messagesPriceGapRecords: 1 },
    { codexBaselines: 0, codexConflicts: 0, codexSnapshots: 1 },
  ]) {
    expect(verifiedUsage({ ...report, ...change }, request)).toBe(false);
  }
  const other = { ...query, source: "realtime_provisional" };
  const realtime = calendarFixture(other, {});
  expect(verifiedUsage({ ...realtime, cacheWritePriceGapRecords: 0, responsesPriceGapRecords: 1 }, other)).toBe(false);
});
