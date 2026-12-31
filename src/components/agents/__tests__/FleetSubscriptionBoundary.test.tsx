import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const key = "acct:demo|src:codex|env:local|run:*|reset:1546300800000";
const endpoint = "orchestration_subscription_balance";
const el = (id: string) => screen.getByTestId("fleet-" + id);
const click = (id: string) => fireEvent.click(el(id));
const change = (id: string, value: string) => fireEvent.change(el(id), { target: { value } });
const writes = () => invoke.mock.calls.flatMap(([cmd, arg]) =>
  cmd === "orchestration_request" && arg.request.command === "budget.set" ? [arg.request.params] : []);

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  window.history.replaceState({}, "", url);
  setLocale(locale);
  vault.setState(vault.getInitialState(), true);
});

async function open(query = "1") {
  window.history.replaceState({}, "", "/?fleetFixture=budget-renewal&signedCycle=" + query);
  resetOrchestrationStub();
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  expect(screen.queryByTestId("fleet-period-lookup")).toBeNull();
  change("budget-target", "composite");
  await screen.findByTestId("fleet-composite-policy");
  change("composite-policy", key);
  click("budget-read");
  await screen.findByTestId("fleet-period-lookup");
}

async function choose() {
  click("period-lookup");
  expect(await screen.findByTestId("fleet-period-offer")).toHaveTextContent("2099-01-01T00:00:00.987Z");
  expect(el("period-select")).not.toBeChecked();
  click("period-select");
}

it.each([false, true])("uses signed milliseconds with a separate limit, consent, and carry review %s", async (carry) => {
  await open(carry ? "1&pendingTurns=1" : "1");
  await choose();
  expect(el("budget-reset-date")).toBeDisabled();
  expect(el("budget-reset-date")).toHaveValue("");
  expect(el("limit")).toHaveValue("");
  expect(el("budget-renew-confirm")).toBeDisabled();
  change("limit", "3.123456789");
  expect(el("budget-renew")).toBeDisabled();
  click("budget-renew-confirm");
  expect(el("budget-renew")).toBeEnabled();
  click("budget-renew");
  await waitFor(() => expect(screen.queryByTestId("fleet-period-select")).toBeNull());
  await waitFor(() => expect(el("budget-history")).toHaveTextContent("$2.5"));
  expect(writes()).toEqual([{
    scopeKey: key, inheritComposite: true, limitNano: "3123456789", renewalReview: "2".repeat(64),
    renewExpectedResetAtMs: Date.UTC(2020, 0, 1), resetAtMs: Date.UTC(2099, 0, 1) + 987,
    ...(carry ? { carryReview: "b".repeat(64) } : {}),
    subscriptionBoundary: { runId: "run-billing-1", review: "f".repeat(64), confirmed: true },
  }]);
});

it("discards manual consent on lookup and restores the manual date only after deselection", async () => {
  await open();
  change("budget-reset-date", "2098-03-02T11:10");
  change("limit", "6");
  click("budget-renew-confirm");
  expect(el("budget-renew")).toBeEnabled();
  await choose();
  expect(el("budget-renew-confirm")).not.toBeChecked();
  click("budget-renew-confirm");
  click("period-select");
  expect(el("budget-reset-date")).toHaveValue("2098-03-02T11:10");
  expect(el("budget-renew-confirm")).not.toBeChecked();
  expect(el("budget-renew")).toBeDisabled();
  click("budget-renew-confirm");
  click("budget-renew");
  await waitFor(() => expect(writes()).toHaveLength(1));
  expect(writes()[0]).not.toHaveProperty("subscriptionBoundary");
  expect(writes()[0].resetAtMs).toBe(Date.parse("2098-03-02T11:10"));
});

it("does not silently choose a report with an absent or ambiguous pair", async () => {
  await open("absent");
  click("period-lookup");
  expect(await screen.findByTestId("fleet-period-none")).toHaveTextContent("No unique consecutive pair");
  expect(el("budget-reset-date")).toBeEnabled();
  expect(screen.queryByTestId("fleet-period-select")).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(el("period-none")).toHaveTextContent("可手动输入日期");
  expect(writes()).toEqual([]);
});

it("rejects malformed provider, period and identity fields and ignores a late response after relock", async () => {
  await open();
  const response = await invokeOrchestration<{ generation: string; result: { boundary: Record<string, unknown> } }>(
    endpoint, { request: { generation: fleet.getState().generation,
      action: { type: "boundary", runId: "run-billing-1", scopeKey: key, renewalReview: "2".repeat(64) } } });
  for (const patch of [{ provider: "other" }, { startMs: 1 }, { previousStartMs: 0 }, { accountAlias: "wrong" },
    { revision: "0" }, { endMs: 0 }, { review: "x" }, { unexpected: true }]) {
    invoke.mockResolvedValueOnce({ ...response, result: { ...response.result, boundary: { ...response.result.boundary, ...patch } } });
    await act(async () => { click("period-lookup"); });
    expect(el("period-error")).toHaveTextContent("could not be verified");
    expect(screen.queryByTestId("fleet-period-select")).toBeNull();
  }
  let finish!: (value: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  click("period-lookup");
  expect(el("period-lookup")).toBeDisabled();
  act(() => vault.setState({ securityEpoch: 7, state: "locked" }));
  await act(async () => { finish(response); });
  expect(screen.queryByTestId("fleet-period-offer")).toBeNull();
  expect(writes()).toEqual([]);
});

it("does not accept an otherwise current renewal if the signed boundary acknowledgement was lost", async () => {
  await open();
  await choose();
  change("limit", "9");
  click("budget-renew-confirm");
  invoke.mockImplementationOnce(async (cmd, args) => {
    const value = await invokeOrchestration<{ result: { subscriptionBoundaryReview?: string } }>(cmd, args);
    delete value.result.subscriptionBoundaryReview;
    return value;
  });
  click("budget-renew");
  expect(await screen.findByTestId("fleet-tools-error")).toHaveTextContent("Could not confirm the closing amounts");
  await waitFor(() => expect(screen.queryByTestId("fleet-budget-history")).toBeNull());
  expect(screen.queryByTestId("fleet-period-select")).toBeNull();
  expect(writes()).toHaveLength(1);
  expect(screen.queryByText(/New period saved/)).toBeNull();
});

async function plain(openAutomation: boolean, cycle = "1") {
  window.history.replaceState({}, "", "/?fleetFixture=budget-renewal&signedCycle=" + cycle);
  resetOrchestrationStub();
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId(openAutomation ? "fleet-automation-open" : "fleet-run-tools"));
  if (openAutomation) {
    await screen.findByTestId("fleet-automation-select");
    change("automation-select", "cron-run-billing-1");
    click("automation-budget-read");
  } else click("budget-read");
  await screen.findByTestId("fleet-period-turns");
}

it.each(["run", "trigger"])("offers dates from individually billed turns for a %s and omits composite inheritance", async (mode) => {
  await plain(false);
  expect(el("period-turns")).toHaveTextContent("every turn has a verified invoice");
  if (mode === "trigger") {
    await choose();
    change("budget-target", "trigger");
    expect(screen.queryByTestId("fleet-period-select")).toBeNull();
    click("budget-read");
    await screen.findByTestId("fleet-period-lookup");
  }
  await choose();
  expect(el("budget-reset-date")).toBeDisabled();
  expect(el("limit")).toHaveValue("");
  change("limit", "4");
  click("budget-renew-confirm");
  expect(el("budget-renew")).toBeEnabled();
  click("budget-renew");
  await waitFor(() => expect(el("budget-history")).toHaveTextContent("$2.5"));
  expect(writes()).toEqual([{
    scopeKey: mode === "run" ? "run:run-billing-1" : "trigger:cron-run-billing-1",
    limitNano: "4000000000", renewalReview: (mode === "run" ? "1" : "3").repeat(64),
    renewExpectedResetAtMs: Date.UTC(2020, 0, 1), resetAtMs: Date.UTC(2099, 0, 1) + 987,
    subscriptionBoundary: { runId: "run-billing-1", review: "f".repeat(64), confirmed: true },
  }]);
  expect(screen.queryByTestId("fleet-period-turns")).toBeNull();
});

it("preserves the trigger, per-turn holds and independent consent when renewing from automation", async () => {
  await plain(true, "1&pendingTurns=1");
  const date = screen.getByLabelText(/Budget period end/);
  fireEvent.change(date, { target: { value: "2098-03-02T11:10" } });
  change("automation-limit", "4");
  click("automation-renew-confirm");
  expect(el("automation-renew")).toBeEnabled();
  await choose();
  expect(date).toBeDisabled();
  expect(el("automation-renew-confirm")).not.toBeChecked();
  expect(el("automation-renew")).toBeDisabled();
  click("period-select");
  expect(date).toHaveValue("2098-03-02T11:10");
  click("period-select");
  click("automation-renew-confirm");
  click("automation-renew");
  await screen.findByText(/Dispatch and resume remain blocked/);
  expect(writes()).toEqual([{
    scopeKey: "trigger:cron-run-billing-1", limitNano: "4000000000", renewalReview: "3".repeat(64),
    renewExpectedResetAtMs: Date.UTC(2020, 0, 1), resetAtMs: Date.UTC(2099, 0, 1) + 987,
    carryReview: "b".repeat(64), subscriptionBoundary: { runId: "run-billing-1", review: "f".repeat(64), confirmed: true },
  }]);
  expect(el("automation-toggle")).toHaveTextContent("Disable schedule");
  expect(screen.queryByTestId("fleet-period-select")).toBeNull();
  expect(invoke.mock.calls.some(([, args]) => args?.request?.command === "trigger.register")).toBe(false);
});

it("a missing signed acknowledgement in the automation view cannot reopen a pending decision", async () => {
  await plain(true);
  await choose();
  change("automation-limit", "9");
  click("automation-renew-confirm");
  invoke.mockImplementationOnce(async (cmd, args) => {
    const value = await invokeOrchestration<{ result: { subscriptionBoundaryReview?: string } }>(cmd, args);
    delete value.result.subscriptionBoundaryReview;
    return value;
  });
  click("automation-renew");
  await screen.findByText(/Could not confirm the closing amounts/);
  expect(screen.queryByTestId("fleet-period-select")).toBeNull();
  expect(screen.queryByTestId("fleet-automation-renew")).toBeNull();
  expect(writes()).toHaveLength(1);
});

it("does not infer a signed date or inherit an earlier decision when the selected schedule changes", async () => {
  await plain(true, "absent");
  click("period-lookup");
  expect(await screen.findByTestId("fleet-period-none")).toHaveTextContent("enter a date manually");
  expect(screen.getByLabelText(/Budget period end/)).toBeEnabled();
  change("automation-select", "cron-archived-history");
  expect(screen.queryByTestId("fleet-period-none")).toBeNull();
  expect(screen.queryByTestId("fleet-period-lookup")).toBeNull();
  expect(writes()).toEqual([]);
});

it("never keeps an invoice-derived selection after capability withdrawal", async () => {
  await plain(false);
  await choose();
  act(() => fleet.setState({ capabilities: ["billing.boundary", "run.tools"] }));
  expect(screen.queryByTestId("fleet-period-lookup")).toBeNull();
  expect(el("budget-reset-date")).toBeEnabled();
  expect(writes()).toEqual([]);
});

it.each([false, true])("requires fresh consent for the restored manual date after withdrawal (automation=%s)", async (automation) => {
  await plain(automation);
  const date = automation ? screen.getByLabelText(/Budget period end/) : el("budget-reset-date");
  fireEvent.change(date, { target: { value: "2098-03-02T11:10" } });
  await choose();
  change(automation ? "automation-limit" : "limit", "4");
  const renewal = automation ? "automation-renew" : "budget-renew";
  click(renewal + "-confirm");
  expect(el(renewal)).toBeEnabled();
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((c) => c !== "billing.turnBoundary") }));
  expect(date).toHaveValue("2098-03-02T11:10");
  expect(date).toBeEnabled();
  expect(el(renewal + "-confirm")).not.toBeChecked();
  expect(el(renewal)).toBeDisabled();
  expect(writes()).toEqual([]);
});

const members = [
  { accountAlias: "1111111111111111", planId: "monthly", currency: "USD", turns: 1, previousRevision: "3", revision: "5" },
  { accountAlias: "eeeeeeeeeeeeeeee", planId: "studio", currency: "EUR", turns: 2, previousRevision: "7", revision: "11" },
];

it.each([false, true])("requires review of every account and a separate limit for the owned target (automation=%s)", async (automation) => {
  await plain(automation, automation ? "group&pendingTurns=1" : "group");
  expect(el("period-turns")).toHaveTextContent("Each account keeps its own balance");
  await choose();
  expect(el("period-offer")).toHaveTextContent("2019-01-01T00:00:00.000Z");
  expect(el("period-accounts")).toHaveTextContent("1111111111111111 · monthly · USD · Turns · 1 · Previous report v3 · Current report v5");
  expect(el("period-accounts")).toHaveTextContent("eeeeeeeeeeeeeeee · studio · EUR · Turns · 2 · Previous report v7 · Current report v11");
  expect(el("period-accounts").querySelectorAll("li")).toHaveLength(2);
  const [limit, renew] = automation ? ["automation-limit", "automation-renew"] : ["limit", "budget-renew"];
  expect(el(limit)).toHaveValue("");
  expect(el(renew + "-confirm")).toBeDisabled();
  expect(writes()).toEqual([]);
  change(limit, "4");
  click(renew + "-confirm");
  expect(el(renew)).toBeEnabled();
  click("period-select");
  click("period-select");
  expect(el(renew + "-confirm")).not.toBeChecked();
  expect(el(renew)).toBeDisabled();
  click(renew + "-confirm");
  click(renew);
  if (automation) {
    await screen.findByText(/Dispatch and resume remain blocked/);
    expect(el("automation-toggle")).toHaveTextContent("Disable schedule");
  } else await waitFor(() => expect(el("budget-history")).toHaveTextContent("$2.5"));
  expect(screen.queryByTestId("fleet-period-accounts")).toBeNull();
  expect(writes()).toEqual([{
    scopeKey: automation ? "trigger:cron-run-billing-1" : "run:run-billing-1",
    limitNano: "4000000000", renewalReview: (automation ? "3" : "1").repeat(64),
    renewExpectedResetAtMs: Date.UTC(2020, 0, 1), resetAtMs: Date.UTC(2099, 0, 1) + 987,
    ...(automation ? { carryReview: "b".repeat(64) } : {}),
    subscriptionBoundary: { runId: "run-billing-1", review: (automation ? "e" : "d").repeat(64), confirmed: true, accounts: members },
  }]);
  expect(invoke.mock.calls.some(([, args]) => args?.request?.command === "trigger.register")).toBe(false);
  expect(invoke.mock.calls.find(([cmd]) => cmd === endpoint)?.[1].request.action.includeAccounts).toBe(true);
});

it("rejects partial, excessive, duplicated, unsorted and unrelated account evidence", async () => {
  await plain(false, "group");
  const response = await invokeOrchestration<{ generation: string; result: { boundary: Record<string, unknown> } }>(
    endpoint, { request: { generation: fleet.getState().generation,
      action: { type: "boundary", runId: "run-billing-1", scopeKey: "run:run-billing-1",
        renewalReview: "1".repeat(64), includeAccounts: true } } });
  const [a, b] = members;
  const many = Array.from({ length: 9 }, (_, i) => ({ ...a, accountAlias: String(i).repeat(16) }));
  for (const accounts of [
    null, [], [a], [b, a], [a, a], [a, null], many, [a, { ...b, turns: 0 }], [a, { ...b, turns: 128 }],
    [a, { ...b, turns: 1.5 }], [a, { ...b, accountAlias: "raw-login" }], [a, { ...b, currency: "BAD" }],
    [a, { ...b, revision: "9223372036854775808" }], [a, { ...b, planId: "" }], [a, { ...b, instance: "private" }],
  ]) {
    invoke.mockResolvedValueOnce({ ...response, result: { ...response.result, boundary: { ...response.result.boundary, accounts } } });
    await act(async () => { click("period-lookup"); });
    expect(el("period-error")).toHaveTextContent("could not be verified");
    expect(screen.queryByTestId("fleet-period-accounts")).toBeNull();
    expect(screen.queryByTestId("fleet-period-select")).toBeNull();
  }
  await choose();
  act(() => setLocale("zh-CN"));
  expect(el("period-accounts")).toHaveTextContent("2 个回合 · 上期报告 v7 · 本期报告 v11");
  expect(el("period-turns")).toHaveTextContent("账户余额各自独立");
  expect(writes()).toEqual([]);
});

it("withdraws a shared selection on capability loss and rejects a late group on a legacy request", async () => {
  await plain(false, "group");
  change("budget-reset-date", "2098-03-02T11:10");
  await choose();
  change("limit", "4");
  click("budget-renew-confirm");
  expect(el("budget-renew")).toBeEnabled();
  const response = await invokeOrchestration(endpoint, invoke.mock.calls.find(([cmd]) => cmd === endpoint)?.[1]);
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((c) => c !== "billing.sharedBoundary") }));
  expect(screen.queryByTestId("fleet-period-accounts")).toBeNull();
  expect(el("budget-renew-confirm")).not.toBeChecked();
  expect(el("budget-renew")).toBeDisabled();
  expect(el("budget-reset-date")).toHaveValue("2098-03-02T11:10");
  invoke.mockResolvedValueOnce(response);
  click("period-lookup");
  await screen.findByTestId("fleet-period-error");
  expect(invoke.mock.calls.filter(([cmd]) => cmd === endpoint).at(-1)?.[1].request.action).not.toHaveProperty("includeAccounts");
  expect(screen.queryByTestId("fleet-period-select")).toBeNull();
  expect(writes()).toEqual([]);
});

it("keeps explicit composite policies account-specific even on a shared-capable host", async () => {
  await open("group");
  click("period-lookup");
  await screen.findByTestId("fleet-period-none");
  expect(invoke.mock.calls.find(([cmd]) => cmd === endpoint)?.[1].request.action).not.toHaveProperty("includeAccounts");
  expect(screen.queryByTestId("fleet-period-select")).toBeNull();
  expect(writes()).toEqual([]);
});

const hook = { id: "release-hook", kind: "webhook", projectId: "billing-api" };
const retired = { id: "cron-archived-signed", kind: "cron", projectId: "retired-project" };

async function readTrigger(id: string) {
  change("automation-select", id);
  click("automation-budget-read");
  await screen.findByTestId("fleet-period-lookup");
}

it.each([hook, retired])("uses the verified $kind funding history independently of an active origin", async (target) => {
  await plain(true, "trigger&pendingTurns=1");
  await readTrigger(target.id);
  const webhook = target.kind === "webhook";
  await choose();
  expect(el("period-trigger")).toHaveTextContent(webhook
    ? "Webhook release-hook · Verified deliveries · 2 · Billed turns · 3"
    : "Schedule cron-archived-signed · Verified occurrences · 2 · Billed turns · 2");
  expect(invoke.mock.calls.find(([cmd]) => cmd === endpoint)?.[1].request.action).toEqual({
    type: "triggerBoundary", trigger: target, scopeKey: "trigger:" + target.id,
    renewalReview: (webhook ? "8" : "7").repeat(64), includeAccounts: true,
  });
  expect(el("automation-renew-confirm")).toBeDisabled();
  change("automation-limit", "5");
  click("automation-renew-confirm");
  click("automation-renew");
  await screen.findByText(/Dispatch and resume remain blocked/);
  expect(el("automation-toggle")).toHaveTextContent(webhook ? "Resume schedule" : "Disable schedule");
  expect(writes()).toEqual([{
    scopeKey: "trigger:" + target.id, limitNano: "5000000000", renewalReview: (webhook ? "8" : "7").repeat(64),
    renewExpectedResetAtMs: Date.UTC(2020, 0, 1), resetAtMs: Date.UTC(2099, 0, 1) + 987,
    carryReview: "b".repeat(64), subscriptionBoundary: {
      trigger: target, coverage: { occurrences: 2, turns: webhook ? 3 : 2 },
      review: (webhook ? "c" : "a").repeat(64), confirmed: true, ...(webhook ? { accounts: members } : {}),
    },
  }]);
  expect(invoke.mock.calls.some(([, args]) => args?.request?.command === "trigger.register")).toBe(false);
  expect(screen.queryByTestId("fleet-period-trigger")).toBeNull();
});

it("rejects substituted schedules, mixed targets, partial coverage and late receipts from a previous schedule", async () => {
  await plain(true, "trigger");
  await readTrigger(hook.id);
  const original = await invokeOrchestration<{ generation: string; result: { boundary: Record<string, unknown> } }>(endpoint, {
    request: { generation: fleet.getState().generation, action: {
      type: "triggerBoundary", trigger: hook, scopeKey: "trigger:" + hook.id, renewalReview: "8".repeat(64), includeAccounts: true,
    } },
  });
  const boundary = original.result.boundary;
  for (const patch of [
    { trigger: retired }, { trigger: { ...hook, projectId: "other" } }, { trigger: { ...hook, kind: "cron" } },
    { status: "boundary" }, { trigger: { ...hook, secretRef: "private" } }, { runId: "run-billing-1" },
    ...[null, { occurrences: 0, turns: 3 }, { occurrences: 4, turns: 3 }, { occurrences: 2, turns: 2 },
      { occurrences: 1.5, turns: 3 }, { occurrences: 1, turns: 3, witness: "hidden" }]
      .map((coverage) => ({ boundary: { ...boundary, coverage } })),
  ]) {
    invoke.mockResolvedValueOnce({ ...original, result: { ...original.result, ...patch } });
    await act(async () => { click("period-lookup"); });
    expect(el("period-error")).toHaveTextContent("could not be verified");
    expect(screen.queryByTestId("fleet-period-trigger")).toBeNull();
    expect(screen.queryByTestId("fleet-period-select")).toBeNull();
  }
  let finish!: (value: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  click("period-lookup");
  await readTrigger(retired.id);
  await act(async () => { finish(original); });
  expect(screen.queryByTestId("fleet-period-offer")).toBeNull();
  await choose();
  act(() => setLocale("zh-CN"));
  expect(el("period-trigger")).toHaveTextContent("已核验 2 次触发 · 2 个计费回合");
  expect(writes()).toEqual([]);
});

it("removes an approved Webhook after permission withdrawal without falling back to any Run", async () => {
  await plain(true, "trigger");
  await readTrigger(hook.id);
  await choose();
  change("automation-limit", "5");
  click("automation-renew-confirm");
  expect(el("automation-renew")).toBeEnabled();
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((c) => c !== "billing.triggerBoundary") }));
  expect(screen.queryByTestId("fleet-period-lookup")).toBeNull();
  expect(screen.queryByTestId("fleet-period-trigger")).toBeNull();
  expect(el("automation-renew-confirm")).not.toBeChecked();
  expect(el("automation-renew")).toBeDisabled();
  expect(writes()).toEqual([]);
});

it("uses only the independent schedule receipt for a trigger in Run tools", async () => {
  await plain(false, "trigger");
  change("budget-target", "trigger");
  click("budget-read");
  await screen.findByTestId("fleet-period-lookup");
  await choose();
  expect(el("period-trigger")).toHaveTextContent("Schedule cron-run-billing-1");
  change("limit", "4");
  click("budget-renew-confirm");
  click("budget-renew");
  await waitFor(() => expect(el("budget-history")).toHaveTextContent("$2.5"));
  expect(writes()[0].subscriptionBoundary).toEqual({
    trigger: { id: "cron-run-billing-1", kind: "cron", projectId: "billing-api" },
    coverage: { occurrences: 1, turns: 2 }, review: "9".repeat(64), confirmed: true,
  });
});
