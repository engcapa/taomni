import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  applyReport, reportSources, reviewReport, type ReportReview,
} from "../../../lib/orchestration/subscriptionBalance";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetUsageView } from "../FleetUsageView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const generation = "browser-stub-gen-1";
const endpoint = "orchestration_subscription_balance";
const enabled = ["usage-ledger", "billing.subscription", "billing.subscriptionInbox"];
const get = (id: string) => screen.getByTestId("usage-" + id);
const ready = (id: string) => screen.findByTestId("usage-" + id);
const absent = (id: string) => screen.queryByTestId("usage-" + id);
const click = (id: string) => fireEvent.click(get(id));
const select = (key: string) => fireEvent.change(get("report-source"), { target: { value: key.repeat(64) } });
const requests = () => invoke.mock.calls.filter(([cmd]) => cmd === endpoint).map(([, a]) => a.request.action);
const writes = () => requests().filter((r) => r.operation?.type === "apply");

beforeEach(async () => {
  window.history.replaceState({}, "", "/?fleetFixture=subscription-balance&reportInbox=1");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  fleet.setState({ capabilities: enabled, generation, connected: true, windowLabel: "main",
    subscriptionId: "balance-subscription", page: "usage" });
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open() {
  render(<FleetUsageView tasks={[]} />);
  click("balance-open");
  await ready("balance-history");
  click("balance-inbox");
  await ready("report-source");
}

async function preview() {
  await open();
  select("2");
  click("report-review");
  await ready("report-confirm");
}

it("uses the private file for one selected account and never sends a pasted envelope or a path", async () => {
  await open();
  expect(absent("balance-input")).toBeNull();
  expect(absent("report-review")).toBeNull();
  expect(get("report-source")).toHaveValue("");
  select("1");
  expect(get("report-file")).toHaveTextContent("claude-code-0123456789abcdef.subscription.json");
  click("report-review");
  expect(await ready("report-status")).toHaveTextContent("No report has arrived");
  expect(absent("report-apply")).toBeNull();
  select("2");
  expect(absent("report-status")).toBeNull();
  expect(get("report-file")).toHaveTextContent("codex-81aa2ea149653e14.subscription.json");
  click("report-review");
  await ready("report-confirm");
  expect(get("report-source")).toBeDisabled();
  expect(get("balance-summary")).toHaveTextContent("Previous report");
  expect(get("balance-summary")).toHaveTextContent("Remaining at that time EUR 7.499999999");
  expect(get("balance-comparison")).toHaveTextContent("still on hold · 1");
  expect(get("report-apply")).toBeDisabled();
  click("report-confirm");
  fireEvent.keyDown(get("report-confirm"), { key: "Escape", isComposing: true });
  expect(get("report-apply")).toBeEnabled();
  fireEvent.keyDown(get("report-confirm"), { key: "Escape" });
  expect(await ready("report-status")).toHaveTextContent("Review discarded");
  expect(writes()).toEqual([]);
  click("report-review");
  expect(await ready("report-confirm")).not.toBeChecked();
  click("report-confirm");
  click("report-apply");
  click("report-apply");
  expect(await ready("report-status")).toHaveTextContent("Budget holds are unchanged");
  expect(writes()).toEqual([{
    type: "inbox", operation: { type: "apply", sourceRef: "2".repeat(64), review: expect.any(String), confirmed: true },
  }]);
  expect(JSON.stringify(requests())).not.toMatch(/statement|\.json|signatureHex|path|accountAlias|issuer/);
  click("report-review");
  expect(await ready("report-status")).toHaveTextContent("Could not verify a new report");
  expect(absent("report-apply")).toBeNull();
  click("report-close");
  expect(await ready("balance-history")).toHaveTextContent("Remaining at that time EUR 7.499999999");
  expect(get("balance-inbox")).toHaveFocus();
});

it("respects the main-window feature and preserves a manual draft until explicitly cleared", async () => {
  act(() => fleet.setState({ capabilities: enabled.slice(0, 2) }));
  render(<FleetUsageView tasks={[]} />);
  click("balance-open");
  await ready("balance-history");
  expect(absent("balance-inbox")).toBeNull();
  act(() => fleet.setState({ capabilities: enabled }));
  fireEvent.change(get("balance-input"), { target: { value: "manual draft" } });
  expect(get("balance-inbox")).toBeDisabled();
  click("balance-inbox");
  expect(get("balance-input")).toHaveValue("manual draft");
  fireEvent.change(get("balance-input"), { target: { value: "" } });
  click("balance-inbox");
  await ready("report-source");
  select("2");
  act(() => setLocale("zh-CN"));
  expect(get("report-file")).toHaveTextContent("待核验报告文件");
  click("report-review");
  await ready("report-confirm");
  click("report-confirm");
  act(() => fleet.setState({ capabilities: enabled.slice(0, 2) }));
  expect(absent("report-apply")).toBeNull();
  expect(absent("balance-summary")).toBeNull();
  expect(requests().some((r) => r.type === "dismiss")).toBe(true);
  expect(writes()).toEqual([]);
});

it("discards late file results after closing without restoring a pending approval", async () => {
  await open();
  select("2");
  let resolve!: (value: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((finish) => { resolve = finish; }));
  click("report-review");
  expect(get("report-review")).toBeDisabled();
  click("report-close");
  await ready("balance-history");
  const response = await invokeOrchestration(endpoint, { request: { generation, action: {
    type: "inbox", operation: { type: "review", sourceRef: "2".repeat(64) },
  } } });
  await act(async () => { resolve(response); });
  expect(absent("report-confirm")).toBeNull();
  expect(requests().at(-1).type).toBe("dismiss");
  expect(writes()).toEqual([]);
});

it("expires approval and clears a checked source on a Vault transition", async () => {
  await open();
  select("2");
  vi.useFakeTimers();
  await act(async () => { click("report-review"); });
  click("report-confirm");
  await act(async () => { vi.advanceTimersByTime(120001); });
  expect(get("report-status")).toHaveTextContent("review expired");
  expect(absent("report-apply")).toBeNull();
  vi.useRealTimers();
  click("report-review");
  await ready("report-confirm");
  click("report-confirm");
  act(() => vault.setState({ securityEpoch: 11, state: "locked" }));
  expect(absent("report-inbox")).toBeNull();
  expect(absent("balance-open")).toBeNull();
  expect(writes()).toEqual([]);
});

it("does not report success or retry on a missing or changed read-back receipt", async () => {
  await preview();
  click("report-confirm");
  invoke.mockImplementationOnce(async (cmd, args) => {
    const result = await invokeOrchestration<{ result: { recorded: { revision: string } } }>(cmd, args);
    result.result.recorded.revision = "999";
    return result;
  });
  click("report-apply");
  expect(await ready("report-status")).toHaveTextContent("Could not confirm the recorded revision");
  expect(absent("report-apply")).toBeNull();
  expect(absent("balance-summary")).toBeNull();
  expect(absent("report-source")).toBeNull();
  expect(writes()).toHaveLength(1);
  click("report-close");
  await waitFor(() => expect(get("balance-history")).toHaveTextContent("Remaining at that time EUR 7.499999999"));
  expect(writes()).toHaveLength(1);
});

it("rejects ambiguous sources, sensitive fields, stale dates and changed balances or local comparisons", async () => {
  const [one, two] = await reportSources(generation);
  const ticket = await reviewReport(generation, two) as ReportReview;
  const answer = (result: object) => invoke.mockResolvedValueOnce({ generation, result });
  for (const items of [
    [one, one], [two, one], [one, { ...one, sourceRef: two.sourceRef }], [one, { ...two, issuer: "private" }],
    [{ ...one, sourceRef: "unsafe" }], [{ ...two, provider: "other" }], [{ ...one, accountAlias: "raw" }],
  ]) {
    answer({ status: "sources", items });
    await expect(reportSources(generation)).rejects.toThrow();
  }
  const summary = ticket.summary;
  for (const patch of [
    { source: one }, { source: { ...two, issuer: "private" } }, { expiresAtMs: Date.now() - 1 },
    { summary: { ...summary, replay: true } },
    ...[{ accountAlias: one.accountAlias }, { remainingNano: "0" }, { cycleEndMs: Date.now() - 1 }]
      .map((row) => ({ summary: { ...summary, balance: { ...summary.balance, ...row } } })),
  ]) {
    answer({ ...ticket, ...patch });
    await expect(reviewReport(generation, two)).rejects.toThrow();
  }
  const applied = { status: "applied", review: ticket.review, source: two, summary, recorded: summary.balance };
  for (const patch of [
    { source: one }, { recorded: null }, { recorded: { ...summary.balance, revision: "5" } },
    { summary: { ...summary, previous: null } }, { summary: { ...summary, detail: { ...summary.detail, held: 0 } } },
  ]) {
    answer({ ...applied, ...patch });
    await expect(applyReport(generation, two, ticket)).rejects.toThrow();
  }
});
