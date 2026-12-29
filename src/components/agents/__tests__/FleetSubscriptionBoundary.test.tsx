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
  vault.setState(vault.getInitialState(), true);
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
