import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  costRecheck, costReport, currentReport, recoveredReport, providerKey, utcDate, utcDay, utcToday, validCostScope, type CostJob, type CostView,
} from "../../../lib/orchestration/costReport";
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
const endpoint = "orchestration_cost_report";
const id = (name: string) => screen.getByTestId("usage-cost-" + name);
const click = (name: string) => fireEvent.click(id(name));
const fill = (name: string, value: string) => fireEvent.change(id(name), { target: { value } });
const commands = () => invoke.mock.calls.filter(([cmd]) => cmd === endpoint).map(([, arg]) => arg.request.command);
const view = () => render(<AppDialogProvider><FleetUsageView tasks={[]} /></AppDialogProvider>);
const open = async () => {
  click("open");
  await screen.findByTestId("usage-cost-project");
};
const confirm = async () => fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
const today = utcToday();
const selection = { provider: "openai" as const, project: "proj_daily", startMs: today - 7 * utcDay, endMs: today };
const token = "12345678-1234-4234-8234-123456789012";

function pending(): CostJob {
  return { review: token, selection, route: { mode: "direct" }, status: "pending",
    expiresAtMs: Date.now() + 90000, pages: 0, bytes: 0, total: null, reason: null, summary: null };
}
function snapshot(job: CostJob): CostView {
  return { generation, job, route: { mode: "direct" } };
}

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=usage-pricing");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  fleet.setState({ generation, capabilities: ["usage-ledger"], connected: true, windowLabel: "main",
    page: "usage", subscriptionId: "sub-" + "a".repeat(32) });
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", url);
  setLocale(locale);
});

it("requires the typed project and a bounded UTC range before reviewing only the chosen route", async () => {
  view();
  expect(commands()).toHaveLength(0);
  await open();
  expect(id("route-app")).toBeChecked();
  fill("project", "wrong-type");
  expect(id("review")).toBeDisabled();
  fill("project", "proj_test");
  fill("from", utcDate(today - 32 * utcDay));
  expect(id("review")).toBeDisabled();
  fill("from", utcDate(today - 5 * utcDay));
  fill("until", utcDate(today + utcDay));
  expect(id("review")).toBeDisabled();
  fill("until", utcDate(today));
  click("route-manual");
  fill("route-manual-url", "http://user:pass@localhost");
  expect(id("review")).toBeDisabled();
  fill("route-manual-url", "http://127.0.0.1:3131");
  fireEvent.keyDown(id("project"), { key: "Enter", isComposing: true });
  expect(commands()).toHaveLength(1);
  fireEvent.keyDown(id("project"), { key: "Enter" });
  expect(await screen.findByTestId("usage-cost-target")).toHaveTextContent("https://api.openai.com/v1/organization/costs");
  expect(id("target")).toHaveTextContent("proj_test");
  expect(id("target")).toHaveTextContent("http://127.0.0.1:3131");
  expect(id("exercise")).toHaveTextContent("No API key");
  expect(screen.queryByTestId("usage-cost-key")).toBeNull();
  click("send");
  expect(await screen.findByTestId("confirm-dialog-cancel")).toHaveFocus();
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(id("cancel")).toBeEnabled());
  expect(commands().map((command) => command.type)).toEqual(["status", "review"]);
  click("cancel");
  expect(await screen.findByTestId("usage-cost-clear")).toBeEnabled();
  click("clear");
  await screen.findByTestId("usage-cost-project");
  expect(id("route-app")).toBeChecked();
});

it("keeps a single job across reopen, cancels in-flight work and never exposes a partial response", async () => {
  view();
  await open();
  fill("project", "proj_pause");
  click("route-direct");
  click("review");
  await screen.findByTestId("usage-cost-send");
  click("send");
  await confirm();
  expect(await screen.findByTestId("usage-cost-progress")).toHaveTextContent("128 bytes");
  expect(id("progress").querySelector("progress")).not.toHaveAttribute("value");
  expect(screen.queryByTestId("usage-cost-results")).toBeNull();
  click("open");
  expect(screen.queryByTestId("usage-cost-progress")).toBeNull();
  click("open");
  await screen.findByTestId("usage-cost-progress");
  expect(commands().filter((command) => command.type === "exercise")).toHaveLength(1);
  click("cancel");
  await waitFor(() => expect(id("status")).toHaveTextContent("Request stopped"));
  click("clear");
  await screen.findByTestId("usage-cost-project");
  expect(id("route-direct")).toBeChecked();
  expect(JSON.stringify(commands())).not.toContain('"key"');
});

it("renders a Claude workspace report with negative adjustments and visibly missing days", async () => {
  view();
  await open();
  fill("project", "proj_daily");
  fill("provider", "anthropic");
  expect(id("project")).toHaveValue("");
  fill("project", "wrkspc_demo");
  click("review");
  expect(await screen.findByTestId("usage-cost-target")).toHaveTextContent("api.anthropic.com/v1/organizations/analytics/cost");
  click("send");
  await confirm();
  await screen.findByTestId("usage-cost-progress");
  for (let i = 0; i < 2; i++) {
    click("refresh");
    await waitFor(() => expect(id("refresh")).toBeEnabled());
  }
  const summary = await screen.findByTestId("usage-cost-results");
  expect(summary).toHaveTextContent("Reported 2 of 7 days");
  expect(summary).toHaveTextContent("After discounts, before credits");
  expect(summary).toHaveTextContent("−$0.05");
  expect(summary).toHaveTextContent("$1.1845");
  expect(summary).toHaveTextContent("Not reported");
  expect(summary.querySelectorAll("tbody tr")).toHaveLength(7);
  act(() => setLocale("zh-CN"));
  expect(summary).toHaveTextContent("折扣后、抵扣前费用");
  act(() => vault.setState({ state: "locked", securityEpoch: 11 }));
  expect(screen.queryByTestId("usage-cost-results")).toBeNull();
  expect(screen.queryByTestId("usage-cost-open")).toBeNull();
});

it("withdraws the exact native decision and clears its input if Vault authority changes", async () => {
  const job = pending();
  invoke.mockImplementation((cmd, args) => cmd === endpoint ? snapshot(job) : invokeOrchestration(cmd, args));
  view();
  click("open");
  const secret = await screen.findByTestId("usage-cost-key");
  expect(secret).toHaveAttribute("type", "password");
  fill("key", "sk-ant-admin01-wrong_target");
  expect(id("send")).toBeDisabled();
  fill("key", "sk-admin-exercise_only");
  fireEvent.keyDown(secret, { key: "Enter", keyCode: 229 });
  fireEvent.keyDown(secret, { key: "Enter", repeat: true });
  fireEvent.keyDown(secret, { key: "Enter", ctrlKey: true });
  fireEvent.keyDown(secret, { key: "Escape", shiftKey: true });
  expect(id("send")).toBeEnabled();
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  fireEvent.keyDown(secret, { key: "Enter" });
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("proj_daily");
  expect(screen.getByTestId("confirm-dialog-message")).not.toHaveTextContent("exercise_only");
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(secret).toHaveValue(""));
  fill("key", "sk-admin-exercise_only");
  click("send");
  await screen.findByTestId("confirm-dialog-message");
  act(() => vault.setState({ transitionPending: true }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
  expect(secret).toHaveValue("");
  expect(commands()).toEqual([{ type: "status" }]);
});

it("rejects wrong receipts, incomplete ledgers, impossible totals and regressing progress", async () => {
  const job = pending();
  const current = snapshot(job);
  const running = { ...job, status: "reading" as const, bytes: 120 };
  const report: CostJob = {
    ...running, status: "ready", pages: 1, bytes: 300, total: 300,
    summary: {
      reportedDays: 1, amountNano: "1", listNano: null, refreshedAtMs: null,
      days: Array.from({ length: 7 }, (_, i) => ({ startMs: selection.startMs + i * utcDay, amountNano: i === 3 ? "1" : null, listNano: null })),
    },
  };
  const read = (item: CostJob) => currentReport(snapshot(item), generation, { type: "status" }, snapshot(running));
  expect(read(report)).toBe(true);
  for (const patch of [
    { bytes: 10 }, { pages: 0 }, { total: 301 }, { expiresAtMs: job.expiresAtMs + 1 }, { extra: "secret" },
    { route: { mode: "settings" as const } }, { summary: null }, { selection: { ...selection, project: "proj_another" } },
    { summary: { ...report.summary!, reportedDays: 7 } }, { summary: { ...report.summary!, amountNano: "0" } },
    { summary: { ...report.summary!, days: [...report.summary!.days].reverse() } },
    { summary: { ...report.summary!, days: report.summary!.days.slice(0, 6) } },
  ]) expect(read({ ...report, ...patch })).toBe(false);
  expect(validCostScope({ ...selection, project: "proj_other?Key=1" })).toBe(false);
  expect(providerKey("openai", "sk-ant-admin01-wrong_target")).toBe(false);
  expect(providerKey("anthropic", "sk-ant-admin01-verified_format")).toBe(true);
  await expect(costReport(generation, { type: "exercise", review: token }, current)).rejects.toThrow();
  await expect(costReport(generation, { type: "start", key: "sk-admin-not_submitted", confirmed: true, review: token },
    { ...current, previewOnly: true })).rejects.toThrow();
  expect(commands()).toEqual([]);
});

it("reports a proxy error without a direct retry and rejects late data from an older generation", async () => {
  view();
  await open();
  fill("project", "proj_rejected");
  click("review");
  await screen.findByTestId("usage-cost-send");
  click("send");
  await confirm();
  await waitFor(() => expect(id("status")).toHaveTextContent("Check the proxy"));
  expect(commands().map((c) => c.type)).toEqual(["status", "review", "exercise"]);
  let resolve!: (value: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((done) => { resolve = done; }));
  click("refresh");
  act(() => fleet.setState({ generation: "different", windowLabel: "other" }));
  await act(async () => resolve(snapshot(pending())));
  expect(screen.queryByTestId("usage-cost-key")).toBeNull();
  expect(screen.queryByTestId("usage-cost-open")).toBeNull();
});

function withdraw(reason: string) {
  const { subscriptionId, capabilities } = fleet.getState();
  if (reason === "hidden") {
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    document.dispatchEvent(new Event("visibilitychange"));
    hidden.mockReturnValue(false);
    document.dispatchEvent(new Event("visibilitychange"));
  }
  if (reason === "grant") { fleet.setState({ capabilities: [] }); fleet.setState({ capabilities }); }
  if (reason === "tab") { fleet.setState({ page: "feed" }); fleet.setState({ page: "usage" }); }
  if (reason === "settings") { fleet.setState({ settingsOpen: true }); fleet.setState({ settingsOpen: false }); }
  if (reason === "subscription") { fleet.setState({ subscriptionId: "replaced" }); fleet.setState({ subscriptionId }); }
  if (reason === "vault") { vault.setState({ transitionPending: true }); vault.setState({ transitionPending: false }); }
}

async function keyInput() {
  const job = pending();
  invoke.mockImplementation((cmd, args) => cmd === endpoint ? snapshot(job) : invokeOrchestration(cmd, args));
  view();
  click("open");
  const field = await screen.findByTestId("usage-cost-key");
  fill("key", "sk-admin-exercise_only");
  expect(id("send")).toBeEnabled();
  return field;
}

it.each(["hidden", "grant", "tab", "settings", "subscription", "vault"])(
  "erases the key and withdraws confirmation before the same-turn %s owner returns", async (reason) => {
    const secret = await keyInput();
    click("send");
    const submit = await screen.findByTestId("confirm-dialog-confirm");
    await act(async () => { withdraw(reason); submit.click(); });
    expect(commands()).toEqual([{ type: "status" }]);
    expect(secret).toHaveValue("");
    expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
    expect(screen.queryByTestId("usage-cost-target")).toBeNull();
    expect(id("open")).toHaveAttribute("aria-expanded", "false");
    click("open");
    expect(await screen.findByTestId("usage-cost-key")).toHaveValue("");
    expect(id("send")).toBeDisabled();
  },
);

it("never hands off a substituted key after confirmation", async () => {
  const field = await keyInput() as HTMLInputElement;
  click("send");
  await screen.findByTestId("confirm-dialog-confirm");
  field.value = "sk-admin-other_example";
  await act(async () => { await confirm(); });
  expect(commands()).toEqual([{ type: "status" }]);
  expect(field).toHaveValue("");
  expect(id("send")).toBeDisabled();
});

it("does not switch to another cost target on refresh", async () => {
  const field = await keyInput();
  const other = { ...pending(), selection: { ...selection, project: "proj_later" } };
  invoke.mockImplementationOnce(async () => snapshot(other));
  await act(async () => click("refresh"));
  expect(field).toHaveValue("");
  expect(screen.queryByTestId("usage-cost-target")).toBeNull();
  expect(id("error")).toBeVisible();
  expect(commands()).toEqual([{ type: "status" }, { type: "status" }]);
  click("refresh");
  expect(await screen.findByTestId("usage-cost-target")).toHaveTextContent(selection.project);
});

it("drops late status responses after a visibility interruption without stopping the provider job", async () => {
  const job = pending();
  view();
  let finish!: () => void;
  invoke.mockImplementationOnce(() => new Promise((done) => { finish = () => done(snapshot(job)); }));
  click("open");
  await act(async () => { withdraw("hidden"); finish(); });
  expect(screen.queryByTestId("usage-cost-key")).toBeNull();
  expect(screen.queryByTestId("usage-cost-error")).toBeNull();
  expect(commands()).toEqual([{ type: "status" }]);
});

it("requires an unlocked usage owner and a live subscription before accepting a key", () => {
  vault.setState({ state: "empty" });
  view();
  expect(screen.queryByTestId("usage-cost-open")).toBeNull();
  act(() => {
    fleet.setState({ subscriptionId: null });
    vault.setState({ state: "unlocked" });
  });
  expect(screen.queryByTestId("usage-cost-open")).toBeNull();
  expect(commands()).toEqual([]);
});

it.each(["project", "review", "preview", "route"])("retains the original %s across two contradictory refreshes", async field => {
  const original = pending();
  const other = snapshot({
    ...original,
    ...(field === "project" && { selection: { ...selection, project: "proj_replacement" } }),
    ...(field === "review" && { review: "22345678-1234-4234-8234-123456789012" }),
    ...(field === "route" && { route: { mode: "settings" as const } }),
  });
  if (field === "preview") other.previewOnly = true;
  let result = snapshot(original);
  invoke.mockImplementation((name, args) => name === endpoint ? result : invokeOrchestration(name, args));
  view();
  click("open");
  await screen.findByTestId("usage-cost-key");
  fill("key", "sk-admin-exercise_only");
  result = other;
  for (let i = 0; i < 2; i++) {
    await act(async () => click("refresh"));
    expect(id("error")).toBeVisible();
    expect(screen.queryByTestId("usage-cost-target")).toBeNull();
    expect(screen.queryByTestId("usage-cost-send")).toBeNull();
  }
  result = snapshot(original);
  click("refresh");
  expect(await screen.findByTestId("usage-cost-target")).toHaveTextContent(selection.project);
  expect(id("key")).toHaveValue("");
  expect(commands().map(action => action.type)).toEqual(["status", "status", "status", "status"]);
  expect(JSON.stringify(commands())).not.toContain("exercise_only");
});

it("does not replace a terminal statement with a different balanced ledger or progress", () => {
  const original: CostJob = {
    ...pending(), status: "ready", pages: 1, bytes: 128, total: 128,
    summary: {
      reportedDays: 1, amountNano: "8", listNano: null, refreshedAtMs: null,
      days: Array.from({ length: 7 }, (_, i) => ({ startMs: selection.startMs + i * utcDay,
        amountNano: i === 1 ? "8" : null, listNano: null })),
    },
  };
  const accepts = (item: CostJob) => currentReport(snapshot(item), generation, { type: "status" }, snapshot(original));
  expect(accepts(structuredClone(original))).toBe(true);
  const moved = structuredClone(original);
  moved.summary!.days[1].amountNano = null;
  moved.summary!.days[2].amountNano = "8";
  expect(accepts(moved)).toBe(false);
  expect(accepts({ ...original, pages: 2 })).toBe(false);
  expect(accepts({ ...original, total: null })).toBe(false);
  const failed: CostJob = { ...pending(), status: "failed", reason: "route" };
  expect(currentReport(snapshot({ ...failed, reason: "permission" }), generation,
    { type: "status" }, snapshot(failed))).toBe(false);
});

it("checks a lost submit, cancellation or clear against the original receipt without retaining an admin key", () => {
  const job = pending();
  const original = snapshot(job);
  const start = costRecheck(original, { type: "start", review: token, key: "sk-admin-exercise_only", confirmed: true });
  expect(start.action).toEqual({ type: "start", review: token });
  expect(JSON.stringify(start)).not.toContain("exercise_only");
  const reading = snapshot({ ...job, status: "reading", bytes: 11 });
  expect(recoveredReport(reading, start)).toBe(true);
  expect(recoveredReport({ ...reading, previewOnly: true }, start)).toBe(false);
  expect(recoveredReport(snapshot({ ...job, status: "reading", selection: { ...selection, project: "proj_foreign" } }), start)).toBe(false);
  const stop = costRecheck(original, { type: "cancel", review: token });
  const cancelled = snapshot({ ...job, status: "cancelled" });
  expect(recoveredReport(cancelled, stop)).toBe(true);
  expect(recoveredReport(reading, stop)).toBe(false);
  const clear = costRecheck(cancelled, { type: "clear", review: token });
  expect(recoveredReport({ ...cancelled, job: null }, clear)).toBe(true);
  expect(recoveredReport({ ...cancelled, generation: "other", job: null }, clear)).toBe(false);
  const review = costRecheck({ ...original, job: null }, { type: "review", selection, route: job.route });
  expect(recoveredReport(original, review)).toBe(true);
  expect(recoveredReport(snapshot({ ...job, selection: { ...selection, provider: "anthropic", project: "wrkspc_unrelated" } }), review)).toBe(false);
});

it("recovers only the original browser review after two foreign status replies without resubmitting", async () => {
  view();
  await open();
  fill("project", "proj_recheck");
  click("review");
  expect(await screen.findByTestId("usage-cost-target")).toHaveTextContent("proj_recheck");
  for (let i = 0; i < 2; i++) {
    await act(async () => click("refresh"));
    expect(id("error")).toHaveTextContent("same request");
    expect(screen.queryByTestId("usage-cost-send")).toBeNull();
    expect(screen.queryByText(/proj_unrelated/)).toBeNull();
  }
  act(() => setLocale("zh-CN"));
  expect(id("error")).toHaveTextContent("刷新只会核对原请求");
  click("refresh");
  expect(await screen.findByTestId("usage-cost-target")).toHaveTextContent("proj_recheck");
  expect(commands().map(command => command.type)).toEqual(["status", "review", "status", "status", "status"]);
});

it("requires an explicit close and reopen to inspect a different current provider job", async () => {
  const field = await keyInput();
  const other = snapshot({ ...pending(), selection: { ...selection, project: "proj_new" } });
  invoke.mockImplementation((name, args) => name === endpoint ? other : invokeOrchestration(name, args));
  await act(async () => click("refresh"));
  expect(field).toHaveValue("");
  expect(id("error")).toBeVisible();
  click("open");
  click("open");
  expect(await screen.findByTestId("usage-cost-target")).toHaveTextContent("proj_new");
  expect(id("key")).toHaveValue("");
  expect(id("send")).toBeDisabled();
  expect(commands().map(action => action.type)).toEqual(["status", "status", "status"]);
});
