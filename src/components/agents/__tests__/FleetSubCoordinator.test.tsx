import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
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
const title = "Check public README headings";
const prefix = "fleet-sub-";
const field = (suffix: string) => screen.getByTestId(prefix + suffix);
const click = (suffix: string) => fireEvent.click(field(suffix));
const input = (value: string) => fireEvent.change(field("title"), { target: { value } });
const missing = (suffix: string) => expect(screen.queryByTestId(prefix + suffix)).toBeNull();
const writes = () => invoke.mock.calls.filter(([command, args]) =>
  command === "orchestration_request" && args.request.command === "task.create");
const acceptance = () => screen.getByTestId("confirm-dialog-confirm");
const receipt = (requestId: string) => ({
  ok: true, requestId, seq: "10", result: { state: "ready", taskId: "task-" + "e".repeat(32) }, next: "claim_or_observe",
});

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  window.history.replaceState({}, "", "/?fleetFixture=sub-coordinator");
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open() {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await screen.findByTestId(prefix + "title");
  expect(writes()).toHaveLength(0);
}

async function decide() {
  await open();
  input(title);
  click("agree");
  field("review").focus();
  click("review");
  await screen.findByTestId("confirm-dialog-confirm");
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent(title);
}

it("discloses each hold and the exact task, invalidates an edited goal and clears local consent", async () => {
  await open();
  expect(field("source")).toHaveTextContent("Codex · Parent task T-141");
  expect(field("budget")).toHaveTextContent("Run limit USD 0.5 · Committed USD 0.125");
  expect(field("scope")).toHaveTextContent("one read-only task");
  expect(field("agree")).toBeDisabled();
  input("token=not_for_display");
  expect(field("invalid")).toHaveTextContent("512 UTF-8 bytes");
  expect(field("review")).toBeDisabled();
  input(title);
  click("agree");
  expect(field("review")).toBeEnabled();
  input(title + " again");
  expect(field("agree")).not.toBeChecked();
  expect(field("review")).toBeDisabled();
  click("agree");
  act(() => setLocale("zh-CN"));
  expect(field("scope")).toHaveTextContent("不能写入文件");
  expect(field("review")).toHaveTextContent("复核分配");
  click("clear");
  expect(field("title")).toHaveValue("");
  expect(field("title")).toHaveFocus();
  expect(field("agree")).not.toBeChecked();
  expect(writes()).toHaveLength(0);
});

it("restores focus after cancellation, then submits only the displayed root offer once and treats a stale reply as refused", async () => {
  await decide();
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-cancel")); });
  await waitFor(() => expect(field("review")).toHaveFocus());
  expect(writes()).toHaveLength(0);
  click("review");
  await screen.findByTestId("confirm-dialog-confirm");
  const view = fleet.getState().tasks.find((task) => task.id === "T-141")!.subCoordinator;
  await act(async () => { fireEvent.click(acceptance()); });
  expect(await screen.findByTestId(prefix + "status")).toHaveTextContent("refused");
  expect(writes()).toHaveLength(1);
  expect(writes()[0][1].request.params).toEqual({
    runId: "run-billing-1", parentTaskId: "T-141", agentId: "Codex", title,
    requestedScope: ["worktree:read", "delegate.task"],
    spec: { delegateUnder: { review: view, confirmed: true, oneReadOnlyChild: true } },
  });
  missing("review");
  missing("title");
  expect(field("reload")).toBeEnabled();
  await act(async () => { click("reload"); });
  expect(writes()).toHaveLength(1);
  expect(field("agree")).not.toBeChecked();
});

it("refreshes only after an exact creation receipt and ignores a second click", async () => {
  await decide();
  const refresh = vi.spyOn(fleet.getState(), "refresh").mockResolvedValue();
  invoke.mockImplementationOnce(async (_, { request }) => receipt(request.requestId));
  const button = acceptance();
  await act(async () => { fireEvent.click(button); fireEvent.click(button); });
  expect(field("status")).toHaveTextContent("queued");
  expect(writes()).toHaveLength(1);
  expect(refresh).toHaveBeenCalledOnce();
  missing("review");
});

it.each(["vault", "generation", "role", "owner", "scope", "limit", "freeze", "attempt", "dispatch", "root"])(
  "withdraws an open review after a change to %s", async (change) => {
    await decide();
    const old = acceptance();
    await act(async () => {
      const s = fleet.getState();
      if (change === "vault") vault.setState({ state: "locked", securityEpoch: vault.getState().securityEpoch + 1 });
      else if (change === "generation") fleet.setState({ generation: "different" });
      else if (change === "role") fleet.setState({ capabilities: ["delegate.plan", "run.plan"] });
      else if (change === "owner") fleet.setState({ windowLabel: "detached" });
      else if (change === "freeze") fleet.setState({ runs: s.runs.map((r) => ({ ...r, state: "frozen" })) });
      else if (change === "root") fleet.setState({ selectedTaskId: "T-142" });
      else fleet.setState({ tasks: s.tasks.map((t) => t.id !== "T-141" ? t
        : change === "limit" ? { ...t, subCoordinator: { ...t.subCoordinator!, limitNano: "375000000" } }
          : change === "scope" ? { ...t, requestedScope: ["worktree:read", "delegate.task"] }
            : change === "attempt" ? { ...t, attemptCount: 2 } : { ...t, activeDispatchId: "other" }) });
    });
    expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
    fireEvent.click(old);
    expect(writes()).toHaveLength(0);
    expect(screen.queryByDisplayValue(title)).toBeNull();
    if (screen.queryByTestId(prefix + "title")) expect(field("review")).toBeDisabled();
  });

it("clears a draft and withdraws the review when the window is hidden", async () => {
  await decide();
  vi.spyOn(document, "hidden", "get").mockReturnValue(true);
  await act(async () => { document.dispatchEvent(new Event("visibilitychange")); });
  expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
  expect(field("title")).toHaveValue("");
  expect(field("agree")).not.toBeChecked();
  expect(writes()).toHaveLength(0);
});

it("does not send at the deadline, even when the dialog is still present", async () => {
  await decide();
  const expires = fleet.getState().tasks.find((t) => t.id === "T-141")!.subCoordinator!.expiresAtMs;
  vi.spyOn(Date, "now").mockReturnValue(expires);
  await act(async () => { fireEvent.click(acceptance()); });
  expect(writes()).toHaveLength(0);
});

it.each(["timeout", "wrong owner", "IPC"])("keeps a %s response uncertain without resubmitting or reopening the editor", async (kind) => {
  await decide();
  vi.useFakeTimers();
  let resolve!: (arg: unknown) => void;
  invoke.mockReturnValueOnce(new Promise((done) => { resolve = done; }));
  await act(async () => { fireEvent.click(acceptance()); });
  expect(field("status")).toHaveTextContent("Checking");
  missing("review");
  missing("reload");
  const request = writes()[0][1].request;
  if (kind === "timeout") await act(async () => { await vi.advanceTimersByTimeAsync(15_001); });
  await act(async () => { resolve(kind === "IPC" ? { ok: false, requestId: request.requestId, error: { code: "IPC" } }
    : receipt(kind === "timeout" ? request.requestId : "another")); });
  expect(field("status")).toHaveTextContent("unknown");
  expect(field("reload")).toBeEnabled();
  expect(writes()).toHaveLength(1);
  missing("review");
});

function more(mode = "review") {
  window.history.replaceState({}, "", "/?fleetFixture=sub-coordinator&coordinators=" + mode);
  resetOrchestrationStub();
}

async function decideAgain() {
  more();
  await open();
  input(title);
  click("agree");
  expect(field("review")).toBeDisabled();
  click("checked-branches");
  field("review").focus();
  click("review");
  await screen.findByTestId("confirm-dialog-confirm");
}

it("shows the approval order, pending turn and empty assignment in both locales", async () => {
  more();
  await open();
  expect(field("budget")).toHaveTextContent("Run limit USD 0.875 · Committed USD 0.5");
  expect(field("room")).toHaveTextContent("Keep USD 0.375 available");
  expect(field("branches").children).toHaveLength(2);
  expect(field("branches").children[0]).toHaveTextContent("Coordinator task-" + "a".repeat(32) + " (running)");
  expect(field("branches").children[0]).toHaveTextContent("Read-only task task-" + "b".repeat(32) + " (queued)");
  expect(field("branches").children[1]).toHaveTextContent("Read-only task not assigned yet");
  expect(field("checked-branches")).toBeDisabled();
  input(title);
  click("checked-branches");
  expect(field("review")).toBeDisabled();
  click("agree");
  expect(field("review")).toBeEnabled();
  input(title + " again");
  expect(field("agree")).not.toBeChecked();
  expect(field("checked-branches")).not.toBeChecked();
  act(() => setLocale("zh-CN"));
  expect(field("room")).toHaveTextContent("留出 0.375 美元");
  expect(field("branches")).toHaveTextContent("尚未分配只读任务");
  click("checked-branches");
  click("agree");
  click("clear");
  expect(field("title")).toHaveFocus();
  expect(field("checked-branches")).not.toBeChecked();
  expect(field("agree")).not.toBeChecked();
  expect(writes()).toHaveLength(0);
});

it("reviews every previous identity in the final dialog and binds both acknowledgments to one write", async () => {
  await decideAgain();
  const view = fleet.getState().tasks.find((task) => task.id === "T-141")!.additionalCoordinator!;
  const message = screen.getByTestId("confirm-dialog-message");
  for (const row of view.siblings!) {
    expect(message).toHaveTextContent(row.taskId);
    if (row.leaf) expect(message).toHaveTextContent(row.leaf.taskId);
  }
  expect(message).toHaveTextContent("USD 0.375");
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-cancel")); });
  await waitFor(() => expect(field("review")).toHaveFocus());
  expect(writes()).toHaveLength(0);
  click("review");
  await screen.findByTestId("confirm-dialog-confirm");
  const button = acceptance();
  await act(async () => { fireEvent.click(button); fireEvent.click(button); });
  expect(await screen.findByTestId(prefix + "status")).toHaveTextContent("refused");
  expect(writes()).toHaveLength(1);
  expect(writes()[0][1].request.params.spec.delegateUnder).toEqual({
    review: view, confirmed: true, oneReadOnlyChild: true, reviewedSiblings: true,
  });
  missing("checked-branches");
});

it.each(["old", "short", "unclear"])("withholds the additional offer when capability or funding is missing (%s)", async (mode) => {
  more(mode);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await waitFor(() => expect(fleet.getState().selectedTaskId).toBe("T-141"));
  expect(fleet.getState().tasks.find((task) => task.id === "T-141")!.additionalCoordinator).toBeTruthy();
  missing("room");
  missing("title");
  expect(writes()).toHaveLength(0);
});

it.each(["order", "review", "capability", "vault", "leaf"])("withdraws the second approval on a change to %s", async (change) => {
  await decideAgain();
  const old = acceptance();
  await act(async () => {
    const state = fleet.getState();
    if (change === "vault") vault.setState({ state: "locked", securityEpoch: vault.getState().securityEpoch + 1 });
    else if (change === "capability") fleet.setState({
      capabilities: state.capabilities.filter((c) => c !== "delegate.additionalCoordinator"),
    });
    else fleet.setState({ tasks: state.tasks.map((task) => {
      if (!task.additionalCoordinator) return task;
      const view = task.additionalCoordinator;
      const siblings = [...view.siblings!];
      if (change === "order") siblings.reverse();
      if (change === "leaf") siblings[0] = { ...siblings[0], leaf: { ...siblings[0].leaf!, state: "running" } };
      return { ...task, additionalCoordinator: {
        ...view, siblings, review: change === "review" ? "b".repeat(64) : view.review,
      } };
    }) });
  });
  expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
  fireEvent.click(old);
  expect(writes()).toHaveLength(0);
  expect(screen.queryByDisplayValue(title)).toBeNull();
  if (screen.queryByTestId(prefix + "title")) expect(field("checked-branches")).not.toBeChecked();
});

it("reports an old leaf ID as an uncertain reply and never retries it", async () => {
  await decideAgain();
  const refresh = vi.spyOn(fleet.getState(), "refresh").mockResolvedValue();
  invoke.mockImplementationOnce(async (_, { request }) => ({
    ...receipt(request.requestId), result: { taskId: "task-" + "b".repeat(32), state: "ready" },
  }));
  await act(async () => { fireEvent.click(acceptance()); });
  expect(field("status")).toHaveTextContent("unknown");
  expect(writes()).toHaveLength(1);
  expect(refresh).not.toHaveBeenCalled();
  missing("title");
});

async function alternateBranch(mode = "signed", mixed = false) {
  window.history.replaceState({}, "", "/?fleetFixture=sub-coordinator&alternate=" + mode + (mixed ? "&coordinators=mixed" : ""));
  resetOrchestrationStub();
  await open();
}

async function reviewAlternate(mixed = false) {
  await alternateBranch("signed", mixed);
  click("alternate");
  input(title);
  click("agree");
  expect(field("review")).toBeDisabled();
  click("allow-login");
  expect(field("review")).toBeDisabled();
  click("allow-agent");
  if (mixed) {
    expect(field("review")).toBeDisabled();
    click("checked-branches");
  }
  field("review").focus();
  click("review");
  await screen.findByTestId("confirm-dialog-confirm");
}

it("clears the objective and decisions on adapter changes and explains the missing signed login", async () => {
  await alternateBranch("unsigned");
  input(title);
  click("agree");
  click("alternate");
  expect(field("title")).toHaveValue("");
  expect(field("agree")).not.toBeChecked();
  expect(field("allow-agent")).toBeDisabled();
  expect(field("login")).toHaveTextContent("No signed login is configured for Claude Code");
  expect(field("route")).toHaveTextContent("Use Claude Code under Codex");
  act(() => setLocale("zh-CN"));
  expect(field("login")).toHaveTextContent("暂无签名登录");
  expect(field("route")).toHaveTextContent("不会转交上级登录");
  input(title);
  click("agree");
  click("allow-agent");
  click("allow-login");
  expect(field("review")).toBeEnabled();
  input(title + " revised");
  for (const name of ["agree", "allow-agent", "allow-login"]) expect(field(name)).not.toBeChecked();
  click("clear");
  expect(field("title")).toHaveFocus();
  expect(field("alternate")).not.toBeChecked();
  missing("login");
  expect(writes()).toHaveLength(0);
});

it("repeats the selected adapter and login in the owner dialog and sends the complete approval once", async () => {
  await reviewAlternate(true);
  const row = fleet.getState().tasks.find((t) => t.id === "T-141")!;
  const message = screen.getByTestId("confirm-dialog-message");
  expect(message).toHaveTextContent("Assign Claude Code under task T-141");
  expect(message).toHaveTextContent("current signed login for Claude Code");
  expect(message).toHaveTextContent("task agent · Codex");
  expect(message).toHaveTextContent("task agent · Claude Code");
  expect(message).toHaveTextContent("USD 0.375");
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-cancel")); });
  await waitFor(() => expect(field("review")).toHaveFocus());
  expect(writes()).toHaveLength(0);
  click("review");
  const accept = await screen.findByTestId("confirm-dialog-confirm");
  await act(async () => { fireEvent.click(accept); fireEvent.click(accept); });
  expect(await screen.findByTestId(prefix + "status")).toHaveTextContent("refused");
  expect(writes()).toHaveLength(1);
  expect(writes()[0][1].request.params).toEqual({
    runId: "run-billing-1", parentTaskId: "T-141", agentId: "Claude Code", title,
    requestedScope: ["worktree:read", "delegate.task"],
    spec: { delegateUnder: { review: row.additionalCoordinator, alternate: row.alternateCoordinator,
      approvedAgent: true, approvedLogin: true, confirmed: true, oneReadOnlyChild: true, reviewedSiblings: true } },
  });
});

it.each(["login", "capability", "vault", "proof"])("withdraws an alternate decision on a change of %s", async (kind) => {
  await reviewAlternate();
  const pending = acceptance();
  const state = fleet.getState();
  act(() => {
    if (kind === "capability") fleet.setState({ capabilities: state.capabilities.filter((v) => v !== "delegate.alternateCoordinator") });
    else if (kind === "vault") vault.setState({ state: "locked", securityEpoch: vault.getState().securityEpoch + 1 });
    else fleet.setState({ tasks: state.tasks.map((task) => !task.alternateCoordinator ? task : {
      ...task, alternateCoordinator: { ...task.alternateCoordinator,
        ...(kind === "login" ? { signedLogin: false } : { review: "2".repeat(64) }) },
    }) });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  await act(async () => { fireEvent.click(pending); });
  expect(writes()).toHaveLength(0);
  if (kind !== "vault") {
    expect(field("title")).toHaveValue("");
    expect(field("agree")).not.toBeChecked();
    missing("allow-login");
  }
});

it.each(["old", "stale"])("keeps the original action independent of a missing or invalid %s capability", async (mode) => {
  await alternateBranch(mode);
  missing("alternate");
  input(title);
  click("agree");
  expect(field("review")).toBeEnabled();
  click("review");
  await screen.findByTestId("confirm-dialog-confirm");
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("Assign Codex under task T-141");
  expect(writes()).toHaveLength(0);
});

async function completed() {
  more("settled");
  await open();
  expect(field("branches")).toHaveTextContent("completed · Settled USD 0.015000001");
  expect(field("budget")).toHaveTextContent("Committed USD 0.390000001");
  expect(field("room")).toHaveTextContent("Keep USD 0.375 available");
  expect(field("checked-settlements")).toBeDisabled();
  input(title);
  click("checked-branches");
  click("agree");
  expect(field("review")).toBeDisabled();
  click("checked-settlements");
  expect(field("review")).toBeEnabled();
}

it("requires a separate charge decision, restores focus and sends the settled roster only once", async () => {
  await completed();
  input(title + " again");
  for (const name of ["checked-settlements", "checked-branches", "agree"]) {
    expect(field(name)).not.toBeChecked();
    click(name);
  }
  field("review").focus();
  click("review");
  const question = await screen.findByTestId("confirm-dialog-message");
  expect(question).toHaveTextContent("completed · Settled USD 0.015000001");
  expect(question).toHaveTextContent("I checked the settled charges");
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-cancel")); });
  await waitFor(() => expect(field("review")).toHaveFocus());
  expect(writes()).toHaveLength(0);
  click("review");
  const button = await screen.findByTestId("confirm-dialog-confirm");
  await act(async () => { fireEvent.click(button); fireEvent.click(button); });
  expect(await screen.findByTestId(prefix + "status")).toHaveTextContent("refused");
  expect(writes()).toHaveLength(1);
  const choice = writes()[0][1].request.params.spec.delegateUnder;
  expect(choice).toMatchObject({ reviewedSiblings: true, reviewedSettlements: true, oneReadOnlyChild: true });
  expect(choice.review.siblings[0].leaf).toMatchObject({ state: "completed", settledNano: "15000001" });
  missing("checked-settlements");
});

it.each(["capability", "vault", "cost"])("drops the old settlement dialog on a change in %s", async (change) => {
  await completed();
  click("review");
  const old = await screen.findByTestId("confirm-dialog-confirm");
  act(() => {
    const state = fleet.getState();
    if (change === "vault") vault.setState({ state: "locked", securityEpoch: vault.getState().securityEpoch + 1 });
    else if (change === "capability") fleet.setState({
      capabilities: state.capabilities.filter((value) => value !== "delegate.settledLeaf"),
    });
    else fleet.setState({ tasks: state.tasks.map((task) => {
      if (!task.additionalCoordinator) return task;
      const next = structuredClone(task);
      const item = next.additionalCoordinator!.siblings![0].leaf;
      if (item?.state === "completed") item.settledNano = "15000000";
      return next;
    }) });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  fireEvent.click(old);
  expect(writes()).toHaveLength(0);
  if (change === "cost") expect(field("checked-settlements")).not.toBeChecked();
});

async function closedBranch() {
  more("closed");
  await open();
  expect(field("branches")).toHaveTextContent("closed · Settled USD 0.020000003");
  expect(field("branches")).toHaveTextContent("completed · Settled USD 0.015000001");
  expect(field("budget")).toHaveTextContent("Committed USD 0.285000004");
  expect(field("room")).toHaveTextContent("Keep USD 0.375 available");
  expect(field("checked-closed")).toBeDisabled();
  input(title);
  for (const name of ["agree", "checked-branches", "checked-settlements", "checked-closed"]) {
    expect(field("review")).toBeDisabled();
    click(name);
  }
  expect(field("review")).toBeEnabled();
}

it("checks both settled amounts again and makes only a distinct appointment", async () => {
  await closedBranch();
  input(title + " again");
  for (const name of ["checked-closed", "checked-settlements", "checked-branches", "agree"]) {
    expect(field(name)).not.toBeChecked();
    click(name);
  }
  click("review");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  expect(dialog).toHaveTextContent("closed · Settled USD 0.020000003");
  expect(dialog).toHaveTextContent("completed · Settled USD 0.015000001");
  expect(dialog).toHaveTextContent("keeps the previous ones closed");
  const confirm = screen.getByTestId("confirm-dialog-confirm");
  await act(async () => { fireEvent.click(confirm); fireEvent.click(confirm); });
  expect(await screen.findByTestId(prefix + "status")).toHaveTextContent("refused");
  expect(writes()).toHaveLength(1);
  const op = writes()[0][1].request.params.spec.delegateUnder;
  expect(op).toMatchObject({ reviewedSettlements: true, reviewedClosedBranches: true, reviewedSiblings: true });
  expect(op.review.siblings[0]).toMatchObject({ state: "completed", settledNano: "20000003" });
});

it.each(["cost", "capability"])("withdraws a closed coordinator decision on changed %s", async (kind) => {
  await closedBranch();
  click("review");
  const confirm = await screen.findByTestId("confirm-dialog-confirm");
  act(() => {
    const state = fleet.getState();
    if (kind === "capability") fleet.setState({ capabilities: state.capabilities.filter((c) => c !== "delegate.closedBranch") });
    else fleet.setState({ tasks: state.tasks.map((task) => {
      if (!task.additionalCoordinator) return task;
      const copy = structuredClone(task);
      const old = copy.additionalCoordinator!.siblings![0];
      if (old.state === "completed") old.settledNano = "20000002";
      return copy;
    }) });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  fireEvent.click(confirm);
  expect(writes()).toHaveLength(0);
  if (kind === "cost") expect(field("checked-closed")).not.toBeChecked();
  else missing("checked-closed");
});

async function unusedBranch() {
  more("unused");
  await open();
  expect(field("branches")).toHaveTextContent("No read-only task was assigned before exit");
  expect(field("branches")).toHaveTextContent("Read-only task not assigned yet");
  expect(field("budget")).toHaveTextContent("Committed USD 0.270000003");
  expect(field("room")).toHaveTextContent("Keep USD 0.375 available");
  missing("checked-closed");
  expect(field("checked-unused")).toBeDisabled();
  input(title);
  for (const name of ["agree", "checked-branches", "checked-settlements", "checked-unused"]) {
    expect(field("review")).toBeDisabled();
    click(name);
  }
  expect(field("review")).toBeEnabled();
}

it("shows the retired right and a single charge, then requires a separate one-time acknowledgment", async () => {
  await unusedBranch();
  input(title + " new");
  for (const name of ["checked-unused", "checked-settlements", "checked-branches", "agree"]) {
    expect(field(name)).not.toBeChecked();
    click(name);
  }
  click("review");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  expect(dialog).toHaveTextContent("closed · Settled USD 0.020000003");
  expect(dialog).toHaveTextContent("No read-only task was assigned before exit");
  expect(dialog).toHaveTextContent("The unused assignment expired");
  expect(dialog).not.toHaveTextContent("both charges");
  const confirm = screen.getByTestId("confirm-dialog-confirm");
  await act(async () => { fireEvent.click(confirm); fireEvent.click(confirm); });
  expect(await screen.findByTestId(prefix + "status")).toHaveTextContent("refused");
  expect(writes()).toHaveLength(1);
  const op = writes()[0][1].request.params.spec.delegateUnder;
  expect(op).toMatchObject({ reviewedSettlements: true, reviewedUnusedAssignments: true });
  expect(op).not.toHaveProperty("reviewedClosedBranches");
  expect(op.review.siblings[0]).toMatchObject({ state: "completed", leaf: null, unusedAssignment: true });
});

it.each(["receipt", "capability", "vault"])("withdraws unused-assignment consent after a changed %s", async (change) => {
  await unusedBranch();
  click("review");
  const confirm = await screen.findByTestId("confirm-dialog-confirm");
  act(() => {
    const state = fleet.getState();
    if (change === "vault") vault.setState({ state: "locked", securityEpoch: vault.getState().securityEpoch + 1 });
    else if (change === "capability") fleet.setState({
      capabilities: state.capabilities.filter((c) => c !== "delegate.unusedAssignment"),
    });
    else fleet.setState({ tasks: state.tasks.map((task) => {
      if (!task.additionalCoordinator) return task;
      const copy = structuredClone(task);
      delete copy.additionalCoordinator!.siblings![0].unusedAssignment;
      return copy;
    }) });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  fireEvent.click(confirm);
  expect(writes()).toHaveLength(0);
  missing("checked-unused");
});
