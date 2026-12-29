import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { acpView } from "../../../lib/orchestration/acpControl";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { acpFixture } from "../../../stubs/commands/orchestrationAccounts";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const command = "orchestration_acp_background";
const request = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const report = () => acpFixture({ request }, request.generation);
const calls = () => invoke.mock.calls.filter(([cmd]) => cmd === command);
const control = (name: string) => screen.getByTestId("fleet-acp-" + name);
const query = (name: string) => screen.queryByTestId("fleet-acp-" + name);

beforeEach(async () => {
  window.history.replaceState({}, "", "/?fleetFixture=acp-background");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await screen.findByTestId("fleet-acp-inspect");
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function read() {
  fireEvent.click(control("inspect"));
  await screen.findByTestId("fleet-acp-choice");
}

async function choose(ordinal: string) {
  fireEvent.change(control("choice"), { target: { value: ordinal } });
  control("cancel").focus();
  fireEvent.click(control("cancel"));
  return screen.findByTestId("confirm-dialog-message");
}

async function submit() {
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-confirm")); });
}

function receipt(ordinal: number, kind: string, status: string) {
  return { ...request, ordinal, kind, status, review: report().review, operationId: "10000000-0000-4000-8000-000000000003" };
}

it("uses separate main-window inspection and a cancellable decision with stable keyboard return", async () => {
  expect(calls()).toHaveLength(0);
  expect(query("cancel")).toBeNull();
  await read();
  expect(calls()[0][1]).toEqual({ request });
  expect(control("cancel")).toBeDisabled();
  expect(screen.getByRole("option", { name: /Terminal #4/ })).toBeDisabled();
  expect(await choose("3")).toHaveTextContent("Tool call #3 in child session #2");
  const cancel = screen.getByTestId("confirm-dialog-cancel");
  expect(cancel).toHaveFocus();
  await act(async () => { fireEvent.keyDown(cancel, { key: "Escape" }); });
  expect(control("cancel")).toHaveFocus();
  expect(calls()).toHaveLength(1);
  expect(await choose("2")).toHaveTextContent("foreground work in Child session #2");
  await submit();
  expect(control("notice")).toHaveTextContent("Cancellation could not be confirmed");
  expect(calls().at(-1)?.[1]).toEqual({ request: { ...request, answer: {
    review: report().review, ordinal: 2, confirmed: true,
  } } });
  expect(query("choice")).toBeNull();
  expect(control("inspect")).toHaveFocus();
  expect(control("background")).toHaveTextContent("execution slot remains in use");
  expect(screen.getByTestId("fleet-task-stop")).toBeEnabled();
  fireEvent.click(screen.getByTestId("fleet-task-item-T-142"));
  expect(query("inspect")).toBeNull();
  expect(query("notice")).toBeNull();
});

it("does not confuse request acknowledgement with child notification or completion", async () => {
  for (const [ordinal, kind, status] of [[1, "terminal", "accepted"], [2, "subagent", "sent"], [3, "toolCall", "accepted"]] as const) {
    await read();
    await choose(String(ordinal));
    invoke.mockResolvedValueOnce(receipt(ordinal, kind, status));
    await submit();
    expect(control("notice")).toHaveTextContent(status === "sent" ? "sent to the child session" : "accepted the cancellation");
    expect(control("notice")).toHaveTextContent("may still be running");
    expect(control("background")).toHaveTextContent("execution slot remains in use");
    expect(query("cancel")).toBeNull();
  }
  act(() => setLocale("zh-CN"));
  expect(control("notice")).toHaveTextContent("仍在运行");
});

it("rejects stale, mismatched, unknown and fabricated cancellation outcomes", async () => {
  for (const change of [
    { generation: "other" }, { dispatchId: "other" }, { taskId: "other" }, { kind: "subagent" },
    { status: "sent" }, { ordinal: 3 }, { review: "other" }, { operationId: "bad" }, { status: "completed" },
    { terminalId: "should-never-display" },
  ]) {
    await read();
    await choose("1");
    invoke.mockResolvedValueOnce({ ...receipt(1, "terminal", "accepted"), ...change });
    await submit();
    expect(control("notice")).toHaveTextContent("could not be confirmed");
    expect(control("notice")).not.toHaveTextContent("should-never-display");
  }
});

it("blocks stale and out-of-context responses before displaying a target", async () => {
  const fixture = report();
  const item = fixture.items[0];
  for (const change of [
    { taskId: "T-142" }, { dispatchId: "disp-142" }, { review: "not-a-token" },
    { expiresAtMs: Date.now() + 240_000 }, { items: [item, item] }, { items: [{ ...item, ordinal: 5000 }] },
    { items: [{ ...item, native: "sensitive" }] }, { items: [{ ...item, kind: "other" }] },
    { items: [{ ...item, parent: 1 }] }, { items: [{ ...item, attempted: "yes" }] },
    { items: [{ ...item, kind: "subagent", parent: 2 }, { ...item, kind: "subagent", ordinal: 2, parent: 1 }] },
  ]) {
    expect(acpView({ ...fixture, ...change }, request)).toBeNull();
  }
  invoke.mockResolvedValueOnce({ ...fixture, items: [{ ...item, terminalId: "hidden" }] });
  await act(async () => { fireEvent.click(control("inspect")); });
  expect(control("notice")).toHaveTextContent("could not be verified");
  expect(query("choice")).toBeNull();
  invoke.mockResolvedValueOnce({ ...fixture, expiresAtMs: 1 });
  await act(async () => { fireEvent.click(control("inspect")); });
  expect(screen.getByText(/list expired/)).toBeVisible();
  expect(query("choice")).toBeNull();
  invoke.mockResolvedValueOnce({ ...fixture, items: [] });
  await act(async () => { fireEvent.click(control("inspect")); });
  expect(screen.getByText(/No current background item/)).toBeVisible();
  expect(query("choice")).toBeNull();
});

it("rechecks authority after dialog confirmation, revocation and selection changes", async () => {
  await read();
  await choose("1");
  const first = screen.getByTestId("confirm-dialog-confirm");
  act(() => vault.setState({ transitionPending: true }));
  expect(query("inspect")).toBeNull();
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  await act(async () => { fireEvent.click(first); });
  expect(calls()).toHaveLength(1);
  act(() => vault.setState({ transitionPending: false, securityEpoch: 3 }));
  await read();
  await choose("2");
  const second = screen.getByTestId("confirm-dialog-confirm");
  act(() => fleet.setState({ windowLabel: "detached" }));
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  await act(async () => { fireEvent.click(second); });
  expect(query("inspect")).toBeNull();
  expect(calls()).toHaveLength(2);
  act(() => fleet.setState({ windowLabel: "main" }));
  await read();
  await choose("1");
  const third = screen.getByTestId("confirm-dialog-confirm");
  act(() => fleet.setState({ capabilities: [] }));
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  await act(async () => { fireEvent.click(third); });
  expect(calls()).toHaveLength(3);
  expect(query("inspect")).toBeNull();
});

it("uses the shared keyboard combobox for long lists and skips unavailable choices", async () => {
  const items = Array.from({ length: 14 }, (_, i) => ({ kind: "terminal", ordinal: i + 1, parent: 0, attempted: i === 13 }));
  invoke.mockResolvedValueOnce({ ...report(), items });
  await read();
  const choice = control("choice");
  choice.focus();
  fireEvent.keyDown(choice, { key: "End" });
  expect(choice).toHaveAttribute("aria-expanded", "true");
  fireEvent.keyDown(choice, { key: "Enter" });
  expect(choice).toHaveAttribute("data-value", "13");
  expect(choice).toHaveFocus();
  expect(control("cancel")).toBeEnabled();
});

function recover(acpRecovery: "reconnecting" | "reconnected" | "unverified") {
  act(() => fleet.setState((s) => ({
    tasks: s.tasks.map((task) => task.id === request.taskId ? { ...task, acpRecovery } : task),
  })));
}

it("drops an old cancellation dialog even when a reconnect snapshot skips the transition and counts match", async () => {
  await read();
  await choose("1");
  const prior = screen.getByTestId("confirm-dialog-confirm");
  expect(query("background-recovered")).toBeNull();
  recover("reconnected");
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(query("choice")).toBeNull();
  expect(control("background-recovered")).toHaveTextContent("check the cancellation options again");
  await act(async () => { fireEvent.click(prior); });
  expect(calls()).toHaveLength(1);
  await read();
  expect(calls()).toHaveLength(2);
  expect(control("cancel")).toBeDisabled();
  act(() => setLocale("zh-CN"));
  expect(control("background-recovered")).toHaveTextContent("重连后，请重新查看可取消的工作");
});

it("ignores the old inspection response after a handover and keeps unverified controls hidden", async () => {
  let finish!: (value: unknown) => void;
  invoke.mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }));
  fireEvent.click(control("inspect"));
  expect(control("inspect")).toBeDisabled();
  recover("reconnecting");
  expect(query("inspect")).toBeNull();
  recover("reconnected");
  await act(async () => { finish(report()); });
  expect(query("choice")).toBeNull();
  expect(control("inspect")).toBeEnabled();
  recover("unverified");
  expect(query("inspect")).toBeNull();
  expect(query("background-recovered")).toBeNull();
  expect(calls()).toHaveLength(1);
});
