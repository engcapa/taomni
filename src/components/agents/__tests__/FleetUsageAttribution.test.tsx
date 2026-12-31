import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { verifiedUsage } from "../../../lib/orchestration/usageCalendar";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { calendarFixture } from "../../../stubs/commands/orchestrationUsage";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const originalUrl = window.location.href;
const originalLocale = getLocale();
const previousVault = vault.getState();
const query = { timezoneName: Intl.DateTimeFormat().resolvedOptions().timeZone, calendarDays: 7 };
const privateQuery = { ...query, dispatchAttribution: true, generation: "g" };
const capabilities = ["usage-ledger", "usage.calendar", "usage.dispatchAttribution"];
const evidence = "usage-dispatch-attribution";
const warning = "usage-dispatch-warning";
const get = (name: string) => screen.getByTestId(name);
const select = (value: string) => fireEvent.change(get("usage-source-filter"), { target: { value } });
const sent = () => invoke.mock.calls.flatMap(([command, args]) =>
  command === "orchestration_request" && args.request.command === "usage.summary" ? [args.request] : []);

async function open() {
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-tab-usage"));
  return screen.findByTestId(evidence);
}

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=usage-calendar&attribution=bad");
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ state: "empty", transitionPending: false, requiresUnlock: false, securityEpoch: 12 });
  setLocale("en");
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  setLocale(originalLocale);
  vault.setState(previousVault, true);
  window.history.replaceState({}, "", originalUrl);
});

it("counts every token once and shows separate unresolved groups without changing costs or usage quality", async () => {
  const block = await open();
  expect(block).toHaveTextContent("Records linked to dispatches · 1 · " + (27300).toLocaleString());
  expect(block).toHaveTextContent("Unassigned records · 1 · " + (12000).toLocaleString());
  expect(block).toHaveTextContent("Records with conflicting links · 1 · " + (8600).toLocaleString());
  expect(get(warning)).toHaveTextContent("count toward usage");
  expect(get(warning)).toHaveTextContent("hold the affected budget");
  expect(get("usage-meter-evidence")).toHaveTextContent("Ambiguous records 0");
  const profile = get("usage-messages-coverage");
  expect(profile).toHaveTextContent("Priority 1 · Batch 0 · Unknown 1 · Conflicts 1");
  expect(profile).toHaveTextContent("Fast 1 · Unknown 2 · Conflicts 0");
  expect(profile).toHaveTextContent("Reported 1 · Unknown 1 · Conflicts 1");
  expect(profile).toHaveTextContent("Output already includes thinking.");
  expect(get("usage-cache-lifetimes")).toHaveTextContent("5-minute cache writes " + (2600).toLocaleString());
  expect(get("usage-cache-lifetimes")).toHaveTextContent("Unknown duration 300 · Conflicting records 1");
  expect(get("usage-week")).toHaveTextContent((47900).toLocaleString());
  expect(get("usage-total-usd")).toHaveTextContent("$0.6400");
  expect(sent().at(-1).params).toEqual({ ...privateQuery, generation: fleet.getState().generation });
  act(() => setLocale("zh-CN"));
  expect(block).toHaveTextContent("派发关联冲突");
  expect(get("usage-cache-lifetimes")).toHaveTextContent("时长未知 300 · 时长冲突 1 条");
  expect(get(warning)).toHaveTextContent("相关预算暂时冻结");
  expect(get(warning)).toHaveTextContent("已计入总用量");
});

it("rejects a one-token mismatch, reloads the exact filter and removes stale warnings on a source change", async () => {
  await open();
  select("claude_jsonl");
  await screen.findByTestId("usage-calendar-error");
  expect(screen.queryByTestId(evidence)).toBeNull();
  expect(screen.queryByTestId(warning)).toBeNull();
  expect(get("usage-total-usd")).toHaveTextContent("—");
  expect(screen.queryByTestId("usage-cache-lifetimes")).toBeNull();
  fireEvent.click(get("usage-calendar-retry"));
  await screen.findByTestId(evidence);
  expect(sent().at(-1).params.source).toBe("claude_jsonl");
  expect(get(warning)).toHaveTextContent("count toward usage");
  select("realtime_provisional");
  const block = await screen.findByTestId(evidence);
  expect(block).toHaveTextContent((47900).toLocaleString());
  expect(screen.queryByTestId(warning)).toBeNull();
  fireEvent.click(get("usage-range-30d"));
  await screen.findByTestId(evidence);
  expect(sent().at(-1).params).toMatchObject({ calendarDays: 30, source: "realtime_provisional" });
  select("codex_jsonl");
  await screen.findByTestId("usage-calendar-error");
  fireEvent.click(get("usage-calendar-retry"));
  await screen.findByText("No metered usage");
  expect(screen.queryByTestId(evidence)).toBeNull();
});

it("requires a matching generation, six safe counters and exact token and record totals", () => {
  const report = calendarFixture(privateQuery, {});
  expect(verifiedUsage(report, privateQuery)).toBe(true);
  expect(verifiedUsage(report, query)).toBe(false);
  const value = report.dispatchAttribution!;
  const damaged = [
    undefined, null, {}, { ...value, generation: "old" }, { ...value, linkedTokens: 27301 },
    { ...value, unassignedRecords: 0, linkedRecords: 2 },
    { ...value, linkedTokens: Number.MAX_SAFE_INTEGER + 1 },
    { ...value, linkedRecords: "1" }, { ...value, disputedRecords: 1.5 },
    { ...value, linkedRecords: -1, disputedRecords: 3 }, { ...value, dispatchId: "unexpected" },
    { ...value, disputedRecords: 0, disputedTokens: 0 },
  ];
  for (const dispatchAttribution of damaged) {
    expect(verifiedUsage({ ...report, dispatchAttribution } as typeof report, privateQuery)).toBe(false);
  }
  const legacy = calendarFixture(query, {});
  expect(verifiedUsage(legacy, query)).toBe(true);
  expect(verifiedUsage(legacy, privateQuery)).toBe(false);
});

it.each(["epoch", "lock", "window", "capability", "calendar"])("drops an in-flight summary after a change in %s", async (what) => {
  fleet.setState({ connected: true, generation: "g", capabilities });
  let complete!: (value: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { complete = resolve; }));
  const request = fleet.getState().fetchUsageSummary();
  await waitFor(() => expect(sent()).toHaveLength(1));
  expect(sent()[0].params).toEqual(privateQuery);
  if (what === "epoch") vault.setState({ securityEpoch: 14 });
  if (what === "lock") vault.setState({ state: "locked" });
  if (what === "window") fleet.setState({ windowLabel: "detached" });
  if (what === "calendar") fleet.setState({ capabilities: ["usage-ledger", "usage.dispatchAttribution"] });
  if (what === "capability") fleet.setState({ capabilities: ["usage-ledger", "usage.calendar"] });
  complete({ ok: true, requestId: sent()[0].requestId, result: calendarFixture(privateQuery, {}) });
  expect(await request).toBeNull();
  expect(fleet.getState().usageSummary).toBeNull();
  expect(fleet.getState().usageLoading).toBe(false);
});

it("keeps the ordinary calendar readable while locked and requires a new authorized reply after unlock", async () => {
  await open();
  const before = sent().length;
  act(() => vault.setState({ state: "locked", requiresUnlock: true, securityEpoch: 13 }));
  expect(screen.queryByTestId(evidence)).toBeNull();
  await waitFor(() => expect(sent().length).toBeGreaterThan(before));
  expect(sent().at(-1).params).toEqual(query);
  await screen.findByTestId("usage-calendar-window");
  expect(fleet.getState().usageSummary?.dispatchAttribution).toBeUndefined();
  act(() => vault.setState({ state: "unlocked", requiresUnlock: false, securityEpoch: 14 }));
  await screen.findByTestId(evidence);
  expect(sent().at(-1).params.dispatchAttribution).toBe(true);
  expect(fleet.getState().usageAttributionEpoch).toBe(14);
});

it("forgets an accepted private total even if no Usage view is mounted", async () => {
  fleet.setState({ connected: true, generation: "g", capabilities });
  const load = async () => {
    invoke.mockImplementationOnce(async (_name, { request }) => ({
      ok: true, requestId: request.requestId, result: calendarFixture(privateQuery, {}),
    }));
    expect((await fleet.getState().fetchUsageSummary())?.dispatchAttribution).toBeDefined();
    expect(fleet.getState().usageAttributionEpoch).toBe(12);
  };
  await load();
  vault.setState({ transitionPending: true });
  expect(fleet.getState().usageSummary).toBeNull();
  expect(fleet.getState().usageAttributionEpoch).toBeNull();
  vault.setState({ transitionPending: false });
  await load();
  await fleet.getState().dispose();
  expect(fleet.getState().usageSummary).toBeNull();
  expect(fleet.getState().usageAttributionEpoch).toBeNull();
});

it("rejects unsolicited dispatch details even on a legacy summary request", async () => {
  fleet.setState({ connected: true, generation: "g", capabilities: ["usage-ledger"] });
  invoke.mockImplementationOnce(async (_name, { request }) => ({
    ok: true, requestId: request.requestId, result: calendarFixture(privateQuery, {}),
  }));
  expect(await fleet.getState().fetchUsageSummary()).toBeNull();
  expect(fleet.getState().usageSummary).toBeNull();
  expect(fleet.getState().usageFailed).toBe(true);
});
