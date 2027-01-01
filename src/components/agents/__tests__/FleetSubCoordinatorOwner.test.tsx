import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OrchestrationSubscriptionSnapshot, OrchestrationTask } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetSubCoordinator } from "../FleetSubCoordinator";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const locale = getLocale();
const url = location.href;
const field = (name: string) => screen.getByTestId("fleet-sub-" + name);
const click = (name: string) => fireEvent.click(field(name));
const absent = (name: string) => expect(screen.queryByTestId("fleet-sub-" + name)).toBeNull();
const confirm = "confirm-dialog-confirm";
const goal = "Read the public release notes";
const root = "T-141";
const taskId = "task-" + "6".repeat(32);
const writes = () => invoke.mock.calls.flatMap(([, args]) => args?.request?.command === "task.create" ? [args.request] : []);
const receipt = () => ({
  ok: true, requestId: writes()[0].requestId, seq: "25", next: "claim_or_observe", result: { taskId, state: "ready" },
});
const update = (change: (row: OrchestrationTask) => OrchestrationTask) =>
  fleet.setState((s) => ({ tasks: s.tasks.map((item) => item.id === root ? change(item) : item) }));

function Detail() {
  const { generation, tasks, selectedTaskId } = fleet();
  const epoch = vault((s) => s.securityEpoch);
  const task = tasks.find((t) => t.id === selectedTaskId);
  return task && <FleetSubCoordinator key={task.id} task={task} generation={generation} epoch={epoch} />;
}

beforeEach(async () => {
  setLocale("en");
  window.history.replaceState({}, "", "/?fleetFixture=sub-coordinator&alternate=signed");
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  const snapshot = await invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState({ ...fleet.getInitialState(), generation: snapshot.generation, connected: true,
    subscriptionId: snapshot.subscriptionId, tasks: snapshot.tasks, selectedTaskId: root, runs: snapshot.runs,
    capabilities: snapshot.capabilities ?? [], approvals: snapshot.approvals, questions: snapshot.questions,
    watermarkSeq: snapshot.watermarkSeq }, true);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.useRealTimers();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", url);
  setLocale(locale);
});

const open = () => render(<AppDialogProvider><Detail /></AppDialogProvider>);

function review(other = false) {
  if (other) click("alternate");
  fireEvent.change(field("title"), { target: { value: goal } });
  click("agree");
  if (other) {
    click("allow-agent");
    click("allow-login");
  }
  click("review");
  return screen.getByTestId(confirm);
}

function cycle() {
  act(() => fleet.setState({ selectedTaskId: "T-142" }));
  absent("title");
  absent("status");
  act(() => fleet.setState({ selectedTaskId: root }));
}

function defer() {
  let resolve!: (result: unknown) => void;
  invoke.mockReturnValueOnce(new Promise((done) => { resolve = done; }));
  return async () => { await act(async () => { resolve(receipt()); }); };
}

it.each(["task", "page", "role", "connection", "window", "subscription", "dispatch", "run", "slot",
  "vault", "scope", "question", "approval", "login", "target", "estimate"])(
  "withdraws a pending assignment synchronously across a transient %s change", async (change) => {
    open();
    const old = review(change === "login" || change === "target");
    const before = fleet.getState();
    await act(async () => {
      if (change === "task") fleet.setState({ selectedTaskId: "T-142" });
      if (change === "page") fleet.setState({ page: "usage" });
      if (change === "role") fleet.setState({ capabilities: before.capabilities.filter((c) => c !== "delegate.status") });
      if (change === "connection") fleet.setState({ connected: false });
      if (change === "window") fleet.setState({ windowLabel: "other" });
      if (change === "subscription") fleet.setState({ subscriptionId: null });
      if (change === "dispatch") fleet.setState({
        tasks: before.tasks.map((item) => item.id === "T-142" ? { ...item, activeDispatchId: "disp-141" } : item),
      });
      if (change === "run") fleet.setState({ runs: [...before.runs, before.runs[0]] });
      if (change === "slot") update((t) => ({ ...t, slotHeld: false }));
      if (change === "vault") vault.setState({ transitionPending: true });
      if (change === "scope") update((t) => ({ ...t, requestedScope: ["delegate.task"] }));
      if (change === "question") fleet.setState({ questions: [
        { ...before.questions[0], taskId: root, dispatchId: "disp-141" },
      ] });
      if (change === "approval") fleet.setState({ approvals: [{
        taskId: root, dispatchId: "disp-141", state: "open",
      } as typeof before.approvals[number]] });
      if (change === "login") update((t) => ({ ...t, alternateCoordinator: { ...t.alternateCoordinator!, signedLogin: false } }));
      if (change === "target") update((t) => ({ ...t, alternateCoordinator: undefined }));
      if (change === "estimate") update((t) => ({ ...t, subCoordinator: { ...t.subCoordinator!, limitNano: "450000000" } }));
      fleet.setState(before, true);
      vault.setState({ transitionPending: false });
      fireEvent.click(old);
    });
    expect(writes()).toEqual([]);
    expect(screen.queryByTestId(confirm)).toBeNull();
    expect(field("title")).toHaveValue("");
    expect(field("agree")).not.toBeChecked();
    expect(field("alternate")).not.toBeChecked();
    expect(field("review")).toBeDisabled();
  });

it("preserves a same-agent decision through a valid renewal or unrelated alternate changes", async () => {
  open();
  const decision = review();
  act(() => fleet.setState({ loading: true }));
  act(() => {
    update((t) => ({ ...structuredClone(t), alternateCoordinator: undefined }));
    fleet.setState({ loading: false, subscriptionId: "renewed" });
  });
  expect(screen.getByTestId(confirm)).toBe(decision);
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("Dispatch disp-141");
  await act(async () => { fireEvent.click(decision); });
  expect(writes()).toHaveLength(1);
  expect(field("status")).toHaveTextContent("refused");
});

it("requires the original managed ACP peer throughout approval", async () => {
  const peer = { name: "Managed", version: "2.0", peerRef: "a".repeat(64) };
  fleet.setState({ acpV2Peer: peer });
  update((task) => ({ ...task, agentId: "acp-v2", subCoordinator: { ...task.subCoordinator!, agentId: "acp-v2" } }));
  open();
  const old = review();
  await act(async () => {
    fleet.setState({ acpV2Peer: { ...peer, peerRef: "b".repeat(64) } });
    fleet.setState({ acpV2Peer: peer });
    fireEvent.click(old);
  });
  expect(writes()).toEqual([]);
  act(() => fleet.setState({ acpV2Peer: { ...peer, isolation: "linux-bwrap-text-v1" } }));
  absent("title");
  act(() => fleet.setState({ acpV2Peer: peer }));
  expect(field("review")).toBeDisabled();
});

it("does not accept a task ID that existed elsewhere before this assignment began", async () => {
  fleet.setState((s) => ({ tasks: [...s.tasks, { ...s.tasks[1], id: taskId, activeDispatchId: null }] }));
  const refresh = vi.spyOn(fleet.getState(), "refresh").mockResolvedValue();
  open();
  const button = review();
  invoke.mockImplementationOnce(async () => receipt());
  await act(async () => { fireEvent.click(button); });
  expect(field("status")).toHaveTextContent("unknown");
  expect(refresh).not.toHaveBeenCalled();
  absent("review");
});

it("keeps a second mount from sending while an earlier request is pending and requires a fresh read", async () => {
  open();
  const button = review(true);
  const finish = defer();
  await act(async () => { fireEvent.click(button); });
  expect(writes()).toHaveLength(1);
  cycle();
  absent("title");
  expect(field("status")).toHaveTextContent("Waiting for the previous assignment");
  expect(screen.queryByDisplayValue(goal)).toBeNull();
  await finish();
  expect(field("status")).toHaveTextContent("unknown");
  cycle();
  absent("review");
  expect(field("reload")).toBeEnabled();
  await act(async () => { click("reload"); });
  expect(field("title")).toHaveValue("");
  expect(field("review")).toBeDisabled();
  expect(writes()).toHaveLength(1);
  const next = review();
  await act(async () => { fireEvent.click(next); });
  expect(writes()).toHaveLength(2);
  expect(field("status")).toHaveTextContent("refused");
});

it("cannot use a late receipt from the old dispatch on a replacement", async () => {
  open();
  const button = review();
  const finish = defer();
  await act(async () => { fireEvent.click(button); });
  act(() => update((task) => ({ ...task, activeDispatchId: "next",
    subCoordinator: { ...task.subCoordinator!, dispatchId: "next", review: "3".repeat(64) } })));
  expect(field("title")).toHaveValue("");
  expect(field("source")).toHaveTextContent("Dispatch next");
  await finish();
  absent("status");
  expect(field("review")).toBeDisabled();
  expect(writes()).toHaveLength(1);
});

it("does not reopen the original objective from a stale button in the restoration batch", () => {
  open();
  fireEvent.change(field("title"), { target: { value: goal } });
  click("agree");
  const previous = field("review");
  act(() => {
    fleet.setState({ connected: false });
    fleet.setState({ connected: true });
    previous.click();
  });
  expect(screen.queryByTestId(confirm)).toBeNull();
  expect(screen.queryByText(new RegExp(goal))).toBeNull();
  expect(field("title")).toHaveValue("");
  expect(field("review")).toBeDisabled();
  expect(writes()).toEqual([]);
});

it("abandons a pending dialog if the objective is edited and then restored", async () => {
  open();
  const old = review();
  fireEvent.change(field("title"), { target: { value: "Edited public title" } });
  fireEvent.change(field("title"), { target: { value: goal } });
  click("agree");
  await act(async () => { fireEvent.click(old); });
  expect(writes()).toEqual([]);
  expect(screen.queryByTestId(confirm)).toBeNull();
  expect(field("review")).toBeEnabled();
});

it.each(["vault", "generation", "window"])("keeps an outstanding request across %s changes without disclosing the goal", async (change) => {
  const refresh = vi.spyOn(fleet.getState(), "refresh").mockResolvedValue();
  open();
  const before = fleet.getState();
  const button = review();
  const finish = defer();
  await act(async () => { fireEvent.click(button); });
  act(() => {
    if (change === "generation") fleet.setState({ generation: "different" });
    if (change === "window") fleet.setState({ windowLabel: "detached" });
    if (change === "vault") vault.setState({ state: "locked", securityEpoch: 2 });
  });
  absent("status");
  if (change === "generation") expect(field("title")).toHaveValue("");
  else absent("title");
  act(() => {
    setLocale("zh-CN");
    fleet.setState(before, true);
    vault.setState({ state: "unlocked" });
  });
  expect(field("status")).toHaveTextContent("等待上一条分配请求返回");
  expect(field("status")).not.toHaveTextContent(goal);
  absent("title");
  absent("review");
  await finish();
  expect(refresh).not.toHaveBeenCalled();
  expect(field("status")).toHaveTextContent("无法确认分配结果");
  await act(async () => { click("reload"); });
  expect(refresh).toHaveBeenCalledOnce();
  absent("review");
  expect(writes()).toHaveLength(1);
});

it("accepts a separately reviewed next branch while a prior receipt is still in flight", async () => {
  open();
  const button = review();
  const finish = defer();
  await act(async () => { fireEvent.click(button); });
  act(() => {
    fleet.setState((s) => ({ capabilities: [...s.capabilities, "delegate.additionalCoordinator"] }));
    update((task) => ({ ...task, subCoordinator: undefined, additionalCoordinator: {
      ...task.subCoordinator!, review: "4".repeat(64), committedNano: "250000000", limitNano: "625000000",
      siblings: [{ taskId, state: "ready", leaf: null }],
    } }));
  });
  expect(field("title")).toHaveValue("");
  expect(field("branches")).toHaveTextContent(taskId);
  fireEvent.change(field("title"), { target: { value: "Second independent assignment" } });
  click("agree");
  expect(field("review")).toBeDisabled();
  click("checked-branches");
  click("review");
  const next = screen.getByTestId(confirm);
  await finish();
  expect(next).toBeVisible();
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("Second independent assignment");
  await act(async () => { fireEvent.click(next); });
  expect(writes()).toHaveLength(2);
  expect(writes()[1].params.spec.delegateUnder.reviewedSiblings).toBe(true);
  expect(field("status")).toHaveTextContent("refused");
});

it("reopens a blank editor only after a new read even with an otherwise identical offer", async () => {
  open();
  const old = review();
  invoke.mockResolvedValueOnce({ ok: false, error: { code: "IPC" } });
  await act(async () => { fireEvent.click(old); });
  expect(field("status")).toHaveTextContent("unknown");
  const refresh = vi.spyOn(fleet.getState(), "refresh").mockResolvedValueOnce(undefined)
    .mockImplementationOnce(async () => {
      fleet.setState((s) => ({ tasks: structuredClone(s.tasks), subscriptionId: "after-reload" }));
    });
  await act(async () => { click("reload"); });
  absent("title");
  expect(field("reload")).toBeEnabled();
  await act(async () => { click("reload"); });
  expect(refresh).toHaveBeenCalledTimes(2);
  expect(field("title")).toHaveValue("");
  expect(field("review")).toBeDisabled();
  await act(async () => { fireEvent.click(old); });
  expect(writes()).toHaveLength(1);
});
