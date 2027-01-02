import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OrchestrationSubscriptionSnapshot as Snapshot } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetHandoff } from "../FleetHandoff";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const originalUrl = window.location.href;
const locale = getLocale();
const receipt = () => screen.getByTestId("fleet-handoff-injected");
const outcome = () => screen.queryByTestId("fleet-handoff-outcome");

function Panel() {
  const source = fleet((s) => s.tasks.find((task) => task.id === "T-145"));
  return source && <FleetHandoff source={source} />;
}

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  window.history.replaceState({}, "", originalUrl);
  setLocale(locale);
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
  for (const [cmd] of invoke.mock.calls) {
    expect(["orchestration_subscribe", "orchestration_unsubscribe"]).toContain(cmd);
  }
});

async function open(value: string) {
  window.history.replaceState({}, "", "/?fleetFixture=handoff-outcome&settled=" + value);
  resetOrchestrationStub();
  await fleet.getState().refresh();
  fleet.getState().selectTask("T-145");
  render(<Panel />);
  expect(receipt()).toHaveTextContent("T-147");
}

it("R2829 separates a later successful retry from the dispatch that acknowledged the diagnosis", async () => {
  await open("failed");
  const latest = fleet.getState().tasks.find((task) => task.id === "T-147");
  expect(latest?.state).toBe("completed");
  expect(latest?.attemptCount).toBe(2);
  expect(outcome()).toHaveTextContent("Receiving attempt 1 failed");
  expect(outcome()).toHaveTextContent("cannot establish whether the diagnosis led to any action");
  expect(outcome()).not.toHaveTextContent(/dispatchId|readIssue|db\.postgres|worker:|permissions|T-146/);
  expect(JSON.stringify(fleet.getState().tasks)).not.toContain("handoffSettlement");
  act(() => setLocale("zh-CN"));
  expect(outcome()).toHaveTextContent("签收时的第 1 次派发已失败");
  expect(outcome()).toHaveTextContent("不能证明执行者是否采纳了诊断");
  fireEvent.click(screen.getByTestId("fleet-handoff-open"));
  expect(outcome()).toBeNull();
});

it.each(["succeeded", "cancelled"])("R2829 projects the original receiving attempt as %s", async (state) => {
  await open(state);
  expect(outcome()).toHaveTextContent(state === "succeeded" ? "Receiving attempt 1 succeeded" : "Receiving attempt 1 was cancelled");
  expect(outcome()).toHaveTextContent("Acknowledged");
  expect(outcome()).toHaveTextContent("Settled");
});

it.each(["unknown", "conflict"])("R2829 leaves a %s settlement at receipt only", async (state) => {
  await open(state);
  expect(receipt()).toHaveTextContent("does not show that the worker acted");
  expect(outcome()).toBeNull();
});

it.each(["lock", "epoch", "hidden", "generation", "subscription", "task", "error", "owner"])(
  "R2829 cannot revive a private settlement after a transient %s change without a new subscription", async (mode) => {
    await open("succeeded");
    expect(outcome()).toBeInTheDocument();
    const original = fleet.getState();
    const user = vault.getState();
    act(() => {
      if (mode === "lock") vault.setState({ state: "locked" });
      if (mode === "epoch") vault.setState({ securityEpoch: user.securityEpoch + 1 });
      if (mode === "generation") fleet.setState({ generation: "replacement" });
      if (mode === "subscription") fleet.setState({ subscriptionId: "different" });
      if (mode === "owner") fleet.setState({ windowLabel: "detached-2" });
      if (mode === "task") fleet.setState({ tasks: original.tasks.map((t) =>
        t.id === "T-147" ? { ...t, attemptCount: 9 } : t) });
      if (mode === "error") fleet.setState({ error: "offline" });
      if (mode === "hidden") document.dispatchEvent(new Event("visibilitychange"));
      vault.setState(user, true);
      fleet.setState(original, true);
    });
    expect(outcome()).toBeNull();
    await act(async () => { await fleet.getState().refresh(); });
    expect(outcome()).toHaveTextContent("Receiving attempt 1 succeeded");
  });

it("R2829 never upgrades a legacy window or an in-flight subscription spanning a lock", async () => {
  await open("succeeded");
  const subscribe = async () => invokeOrchestration<Snapshot>("orchestration_subscribe", {});
  invoke.mockImplementationOnce(async () => {
    const next = await subscribe();
    delete next.windowLabel;
    return next;
  });
  await act(async () => { await fleet.getState().refresh(); });
  expect(outcome()).toBeNull();
  invoke.mockImplementationOnce(async () => {
    const next = await subscribe();
    const user = vault.getState();
    vault.setState({ state: "locked" });
    vault.setState(user, true);
    return next;
  });
  await act(async () => { await fleet.getState().refresh(); });
  expect(outcome()).toBeNull();
  expect(receipt()).toBeInTheDocument();
});
