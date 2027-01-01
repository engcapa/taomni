import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";
import { FleetCompositeBudget } from "../FleetCompositeBudget";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const runId = "run-billing-1";
const key = (account: string) => "acct:" + account + "|src:codex|env:local|run:*|reset:1546300800000";
const raw = key("demo");
const id = (name: string) => screen.getByTestId("fleet-" + name);
const change = (name: string, value: string) => fireEvent.change(id(name), { target: { value } });
const requests = () => invoke.mock.calls.map(([, input]) => input?.request).filter((r) => r?.command.startsWith("budget."));
const mutations = () => requests().filter((r) => r.command === "budget.set");

beforeEach(() => {
  setLocale("en");
  window.history.replaceState({}, "", "/?fleetFixture=budget-renewal");
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  window.history.replaceState({}, "", url);
  setLocale(locale);
  vault.setState(vault.getInitialState(), true);
});

function page(scopes: string[], more = false, extra = {}, stale = false) {
  invoke.mockImplementationOnce(async (_, { request }) => ({
    ok: true, requestId: stale ? "earlier" : request.requestId, result: { runId, scopes, more, ...extra },
  }));
}
function picker() {
  const select = vi.fn();
  render(<FleetCompositeBudget runId={runId} selected="" onSelect={select} owned={() => true} />);
  return select;
}

it.each([
  { name: "out of order", scopes: [key("b"), key("a")] },
  { name: "duplicate", scopes: [raw, raw] },
  { name: "wrong run", scopes: [raw.replace("run:*", "run:other")] },
  { name: "unexpected fields", scopes: [raw], extra: { privateAddress: "example" } },
  { name: "control characters", scopes: [key("hidden\nname")] },
  { name: "ambiguous direction", scopes: [key("prefix\u202esuffix")] },
  { name: "reset overflow", scopes: [raw.replace("1546300800000", "9223372036854775808")] },
  { name: "response to a different request", scopes: [raw], stale: true },
])("rejects the entire policy page for $name", async ({ scopes, extra, stale }) => {
  page(scopes, false, extra, stale);
  const select = picker();
  await screen.findByTestId("fleet-composite-retry");
  expect(screen.queryByTestId("fleet-composite-policy")).toBeNull();
  expect(select).not.toHaveBeenCalled();
});

it("accepts SQLite binary order even where UTF-16 would reverse two account names", async () => {
  page([key("测试"), key("\ue000"), key("\u{10000}")]);
  const select = picker();
  await screen.findByTestId("fleet-composite-policy");
  change("composite-policy", key("\u{10000}"));
  expect(select).toHaveBeenCalledWith(key("\u{10000}"));
});

it("cannot select a key injected into the DOM outside the returned page", async () => {
  page([raw]);
  const select = picker();
  const input = await screen.findByTestId("fleet-composite-policy");
  input.append(new Option("unknown", key("other")));
  change("composite-policy", key("other"));
  expect(select).not.toHaveBeenCalledWith(key("other"));
});

it("refuses a cursor regression and requests only the original cursor on retry", async () => {
  const items = Array.from("abcdefghij", key);
  page(items, true);
  page([key("b")]);
  page([key("k")]);
  const select = picker();
  await screen.findByTestId("fleet-composite-policy");
  fireEvent.click(id("composite-next"));
  fireEvent.click(await screen.findByTestId("fleet-composite-retry"));
  await screen.findByTestId("fleet-composite-policy");
  expect(requests().map((r) => r.params.after)).toEqual([undefined, key("j"), key("j")]);
  expect(select.mock.calls.every(([value]) => !value)).toBe(true);
});

async function choose() {
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  change("budget-target", "composite");
  await screen.findByTestId("fleet-composite-policy");
  change("composite-policy", raw);
  expect(id("budget-read")).toBeEnabled();
}

const conflicting = { error: { code: "IPC", messageKey: "private transport detail", retryable: true } };
function alterReceipt(command: string, changes: Record<string, unknown>) {
  invoke.mockImplementation(async (name, args) => {
    const response = await invokeOrchestration(name, args);
    return args?.request?.command === command ? { ...response as object, ...changes } : response;
  });
}

it.each([
  { name: "conflicting error", changes: conflicting },
  { name: "non-boolean success", changes: { ok: "false" } },
  { name: "unrequested continuation", changes: { next: "private" } },
  { name: "invalid sequence", changes: { seq: "01" } },
])("keeps account names hidden on a page with $name", async ({ changes }) => {
  alterReceipt("budget.status", changes);
  picker();
  await waitFor(() => expect(screen.queryByRole("status")).toBeNull());
  expect(screen.queryByTestId("fleet-composite-policy")).toBeNull();
  expect(screen.getByTestId("fleet-composite-retry")).toBeEnabled();
});

it.each([
  { target: "run", changes: { requestId: "earlier" } },
  { target: "trigger", changes: { requestId: undefined } },
  { target: "composite", changes: conflicting },
])("requires a single matching receipt before showing the $target period", async ({ target, changes }) => {
  if (target === "composite") await choose();
  else {
    render(<AgentsPlatformView />);
    fireEvent.click(await screen.findByTestId("fleet-run-tools"));
    change("budget-target", target);
  }
  alterReceipt("budget.status", changes);
  fireEvent.click(id("budget-read"));
  await waitFor(() => expect(id("budget-read")).toBeEnabled());
  expect(screen.queryByTestId("fleet-budget-history")).toBeNull();
  expect(screen.queryByTestId("fleet-budget-renew")).toBeNull();
  expect(id("tools-error")).toHaveTextContent("Missing or invalid response");
  expect(mutations()).toHaveLength(0);
});

it("does not retry a conflicting success or mark it settled, even when the ledger actually changed", async () => {
  await choose();
  fireEvent.click(id("budget-read"));
  await screen.findByTestId("fleet-budget-renew");
  change("limit", "2");
  change("budget-reset-date", "2099-01-01T00:00");
  fireEvent.click(id("budget-renew-confirm"));
  alterReceipt("budget.set", conflicting);
  fireEvent.click(id("budget-renew"));
  await waitFor(() => expect(id("budget-read")).toBeEnabled());
  expect(screen.queryByTestId("fleet-tools-result")).toBeNull();
  expect(id("tools-error")).toHaveTextContent("Read this budget again");
  expect(screen.queryByTestId("fleet-budget-renew")).toBeNull();
  fireEvent.click(id("budget-read"));
  expect(await screen.findByTestId("fleet-tools-result")).toHaveTextContent("Limit 2");
  expect(mutations()).toHaveLength(1);
});

async function openArchived() {
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-automation-open"));
  await screen.findByTestId("fleet-automation-select");
  change("automation-select", "cron-archived-history");
}

it("ignores old balances for the same archived schedule", async () => {
  await openArchived();
  alterReceipt("budget.status", { requestId: "prior" });
  fireEvent.click(id("automation-budget-read"));
  await waitFor(() => expect(id("automation-budget-read")).toBeEnabled());
  expect(id("automation-budget")).not.toHaveTextContent("Limit 2");
  expect(id("automation-budget")).toHaveTextContent("Missing or invalid response");
});

it.each([
  { fault: "a stale request", changes: { requestId: "earlier" } },
  { fault: "an unexpected result field", changes: { result: {
    scopeKey: "trigger:cron-archived-history", limitNano: "4000000000", account: "private",
  } } },
])("requires a fresh read after an archived schedule change with $fault", async ({ changes }) => {
  await openArchived();
  fireEvent.click(id("automation-budget-read"));
  await waitFor(() => expect(id("automation-budget")).toHaveTextContent("Limit 2"));
  change("automation-limit", "4");
  alterReceipt("budget.set", changes);
  fireEvent.click(id("automation-budget-save"));
  await waitFor(() => expect(id("automation-budget-read")).toBeEnabled());
  expect(id("automation-budget")).toHaveTextContent("Read this budget again");
  fireEvent.click(id("automation-budget-read"));
  await waitFor(() => expect(id("automation-budget")).toHaveTextContent("Limit 4"));
  expect(mutations()).toHaveLength(1);
});

it("recovers all five mixed receipts through explicit reads without repeating a write", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=budget-renewal&budgetReceipts=mixed");
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  fireEvent.click(id("budget-read"));
  expect(await screen.findByTestId("fleet-tools-error")).toHaveTextContent("Missing or invalid response");
  fireEvent.click(id("budget-read"));
  await screen.findByTestId("fleet-budget-renew");
  change("budget-target", "composite");
  fireEvent.click(await screen.findByTestId("fleet-composite-retry"));
  await screen.findByTestId("fleet-composite-policy");
  change("composite-policy", raw);
  fireEvent.click(id("budget-read"));
  await screen.findByTestId("fleet-budget-renew");
  change("limit", "2");
  change("budget-reset-date", "2099-01-01T00:00");
  fireEvent.click(id("budget-renew-confirm"));
  fireEvent.click(id("budget-renew"));
  await waitFor(() => expect(id("tools-error")).toHaveTextContent("Read this budget again"));
  fireEvent.click(id("budget-read"));
  expect(await screen.findByTestId("fleet-budget-history")).toHaveTextContent("$2.5");
  fireEvent.click(id("tools-close"));
  fireEvent.click(id("automation-open"));
  await screen.findByTestId("fleet-automation-select");
  change("automation-select", "cron-archived-history");
  fireEvent.click(id("automation-budget-read"));
  await waitFor(() => expect(id("automation-budget")).toHaveTextContent("Limit 2"));
  change("automation-limit", "4");
  fireEvent.click(id("automation-budget-save"));
  await waitFor(() => expect(id("automation-budget")).toHaveTextContent("Read this budget again"));
  fireEvent.click(id("automation-budget-read"));
  await waitFor(() => expect(id("automation-budget")).toHaveTextContent("Limit 4"));
  change("automation-limit", "5");
  fireEvent.click(id("automation-budget-save"));
  await waitFor(() => expect(id("automation-budget")).toHaveTextContent("Read this budget again"));
  expect(id("automation-budget")).not.toHaveTextContent("Limit 4");
  expect(id("automation-budget")).not.toHaveTextContent("effectUnknown");
  fireEvent.click(id("automation-budget-read"));
  await waitFor(() => expect(id("automation-budget")).toHaveTextContent("Limit 5"));
  expect(mutations().map(({ params }) => [params.scopeKey, params.limitNano])).toEqual([
    [raw, "2000000000"], ["trigger:cron-archived-history", "4000000000"], ["trigger:cron-archived-history", "5000000000"],
  ]);
});

function withdraw(reason: string) {
  const before = fleet.getState();
  if (reason === "vault") {
    vault.setState({ transitionPending: true });
    vault.setState({ transitionPending: false });
  } else if (reason === "hidden") {
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    document.dispatchEvent(new Event("visibilitychange"));
    hidden.mockRestore();
    document.dispatchEvent(new Event("visibilitychange"));
  } else {
    if (reason === "subscription") fleet.setState({ subscriptionId: "replaced" });
    if (reason === "window") fleet.setState({ windowLabel: "detached" });
    if (reason === "capability") fleet.setState({ capabilities: before.capabilities.filter((x) => x !== "run.tools") });
    if (reason === "run") fleet.setState({ runs: [] });
    fleet.setState({ subscriptionId: before.subscriptionId, windowLabel: "main", runs: before.runs, capabilities: before.capabilities });
  }
}

for (const reason of ["vault", "hidden", "window", "subscription", "capability", "run"]) {
  it("does not renew from the old selection after transient " + reason + " withdrawal", async () => {
    await choose();
    fireEvent.click(id("budget-read"));
    await screen.findByTestId("fleet-budget-renew");
    change("limit", "2");
    change("budget-reset-date", "2099-01-01T00:00");
    fireEvent.click(id("budget-renew-confirm"));
    const renew = id("budget-renew");
    expect(renew).toBeEnabled();
    await act(async () => { withdraw(reason); renew.click(); });
    expect(mutations()).toHaveLength(0);
    expect(screen.queryByTestId("fleet-budget-history")).toBeNull();
    expect(screen.queryByTestId("fleet-composite-selected")).toBeNull();
    expect(id("limit")).toHaveValue("");
  });
}

it("does not issue a status read from the former subscription or retain a stale selection", async () => {
  await choose();
  const read = id("budget-read");
  const count = requests().length;
  await act(async () => { withdraw("subscription"); read.click(); });
  await waitFor(() => expect(screen.queryByTestId("fleet-composite-selected")).toBeNull());
  expect(requests()).toHaveLength(count);
});

it("does not enumerate account policies before the vault is unlocked", async () => {
  vault.setState({ state: "empty" });
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  expect(screen.queryByTestId("fleet-composite-policy")).toBeNull();
  expect(Array.from((id("budget-target") as HTMLSelectElement).options).every((option) =>
    option.value !== "composite" || option.disabled)).toBe(true);
  expect(requests()).toHaveLength(0);
});

it("drops a balance returned to another request even when the scope matches", async () => {
  await choose();
  invoke.mockImplementation(async (command, args) => {
    const reply = await invokeOrchestration(command, args);
    return args?.request?.command === "budget.status" ? { ...reply as object, requestId: "other" } : reply;
  });
  fireEvent.click(id("budget-read"));
  await waitFor(() => expect(id("budget-read")).toBeEnabled());
  expect(screen.queryByTestId("fleet-budget-history")).toBeNull();
  expect(screen.queryByTestId("fleet-budget-renew")).toBeNull();
});

it("does not present or repeat a renewal when the echoed request ID is stale", async () => {
  await choose();
  fireEvent.click(id("budget-read"));
  await screen.findByTestId("fleet-budget-renew");
  change("limit", "2");
  change("budget-reset-date", "2099-01-01T00:00");
  fireEvent.click(id("budget-renew-confirm"));
  invoke.mockImplementation(async (command, args) => {
    const reply = await invokeOrchestration(command, args);
    return args?.request?.command === "budget.set" ? { ...reply as object, requestId: "other" } : reply;
  });
  fireEvent.click(id("budget-renew"));
  await waitFor(() => expect(id("budget-read")).toBeEnabled());
  expect(mutations()).toHaveLength(1);
  expect(screen.queryByTestId("fleet-budget-history")).toBeNull();
  expect(screen.queryByTestId("fleet-tools-result")).toBeNull();
});

it("forgets a pending balance after a brief lock and requires a new account choice", async () => {
  await choose();
  let complete!: () => void;
  invoke.mockImplementationOnce(async (command, args) => {
    const response = await invokeOrchestration(command, args);
    await new Promise<void>((finish) => { complete = finish; });
    return response;
  });
  fireEvent.click(id("budget-read"));
  await waitFor(() => expect(complete).toBeDefined());
  await act(async () => { withdraw("vault"); complete(); });
  expect(screen.queryByTestId("fleet-budget-history")).toBeNull();
  expect(screen.queryByTestId("fleet-composite-selected")).toBeNull();
  expect(mutations()).toHaveLength(0);
});
