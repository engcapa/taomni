import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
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
const target = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const control = (name: string) => screen.getByTestId("fleet-acp-" + name);
const missing = (name: string) => expect(screen.queryByTestId("fleet-acp-" + name)).toBeNull();
const calls = () => invoke.mock.calls.filter(([name]) => name === "orchestration_acp_background").map(([, args]) => args.request);
const writes = () => calls().filter((request) => request.answer);
const confirm = "confirm-dialog-confirm";
const review = "30000000-0000-4000-8000-000000000003";
const foreground = { ...target, foreground: true };
const running = () => ({ ...target, status: "running", review, expiresAtMs: Date.now() + 60000 });

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

function switchTasks() {
  fireEvent.click(screen.getByTestId("fleet-task-item-T-142"));
  missing("interrupt-recheck");
  missing("choice");
  expect(screen.queryByTestId(confirm)).toBeNull();
  fireEvent.click(screen.getByTestId("fleet-task-item-T-141"));
}

function deferred() {
  let resolve!: (value: unknown) => void;
  invoke.mockReturnValueOnce(new Promise((done) => { resolve = done; }));
  return (value: unknown) => act(async () => { resolve(value); });
}

async function click(node: HTMLElement) {
  await act(async () => { fireEvent.click(node); });
}

describe.each(["interrupt", "background"])("ACP %s submission", (mode) => {
  const turn = mode === "interrupt";
  const inspect = () => control(turn ? "interrupt" : "inspect");
  const notice = () => control(turn ? "interrupt-notice" : "notice");
  const receipt = () => ({ ...target, ordinal: 1, review: writes()[0].answer.review,
    operationId: "40000000-0000-4000-8000-000000000004",
    status: turn ? "sent" : "accepted", kind: turn ? "foreground" : "terminal" });

  async function open() {
    window.history.replaceState({}, "", "/?fleetFixture=acp-" + mode);
    render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
    fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
    await screen.findByTestId(turn ? "fleet-acp-interrupt" : "fleet-acp-inspect");
  }

  async function decide() {
    await click(inspect());
    if (!turn) {
      fireEvent.change(control("choice"), { target: { value: "1" } });
      await click(control("cancel"));
    }
    return screen.getByTestId(confirm);
  }

  it.each(["selection", "refresh", "access", "epoch", "generation"])("keeps the original write in flight across %s", async (reason) => {
    await open();
    const old = await decide();
    const complete = deferred();
    await click(old);
    expect(writes()).toHaveLength(1);
    if (reason === "selection") switchTasks();
    if (reason === "epoch") act(() => vault.setState((s) => ({ securityEpoch: s.securityEpoch + 1 })));
    if (reason === "refresh") {
      const { loading } = fleet.getState();
      act(() => fleet.setState({ loading: true }));
      act(() => fleet.setState({ loading, subscriptionId: "new" }));
    }
    if (reason === "access") {
      const { capabilities } = fleet.getState();
      act(() => fleet.setState({ capabilities: [] }));
      act(() => fleet.setState({ capabilities }));
    }
    if (reason === "generation") {
      act(() => fleet.setState({ generation: "another-generation" }));
      expect(inspect()).toBeEnabled();
      missing(turn ? "interrupt-notice" : "notice");
      act(() => fleet.setState({ generation: target.generation }));
    }
    expect(notice()).toHaveTextContent("Waiting for the previous request to return");
    expect(inspect()).toBeDisabled();
    await click(inspect());
    expect(calls()).toHaveLength(2);
    expect(screen.getByTestId("fleet-task-stop")).toBeEnabled();
    expect(screen.queryByTestId(confirm)).toBeNull();
    missing("choice");
    await complete(receipt());
    expect(notice()).toHaveTextContent("could not be confirmed");
    await click(old);
    expect(calls()).toHaveLength(2);
    if (turn) {
      expect(inspect()).toBeDisabled();
      expect(control("interrupt-recheck")).toBeEnabled();
    } else {
      expect(inspect()).toBeEnabled();
      await click(inspect());
      expect(control("choice")).toHaveValue("");
      expect(control("cancel")).toBeDisabled();
      expect(writes()).toHaveLength(1);
    }
  });

  it("cannot apply a late receipt or a pending guard to another dispatch", async () => {
    await open();
    const old = await decide();
    const complete = deferred();
    await click(old);
    act(() => fleet.setState((s) => ({ tasks: s.tasks.map((task) => task.id === "T-141"
      ? { ...task, activeDispatchId: "replacement", revision: "9", attemptCount: 2 } : task) })));
    expect(inspect()).toBeEnabled();
    missing(turn ? "interrupt-notice" : "notice");
    await complete(receipt());
    expect(inspect()).toBeEnabled();
    missing(turn ? "interrupt-notice" : "notice");
    expect(calls()).toHaveLength(2);
  });

  it("keeps only the reviewed token and ordinal when the returned object later changes", async () => {
    await open();
    const list = turn ? undefined : acpFixture({ request: target }, target.generation);
    const response = list ?? running();
    const original = response.review;
    invoke.mockResolvedValueOnce(response);
    const confirmButton = await decide();
    response.review = "50000000-0000-4000-8000-000000000005";
    if (list) list.items[0].ordinal = 8;
    await click(confirmButton);
    expect(writes()).toEqual([{ ...(turn ? foreground : target), answer: { review: original, ordinal: 1, confirmed: true } }]);
    expect(notice()).toHaveTextContent("could not be confirmed");
  });

  it.each(["run", "dispatch", "page"])("withdraws a confirmation across a transient %s conflict", async (cause) => {
    await open();
    const old = await decide();
    const prior = fleet.getState();
    await act(async () => {
      if (cause === "run") fleet.setState({ runs: prior.runs.map((row) => ({ ...row, state: "frozen" })) });
      if (cause === "page") fleet.setState({ page: "usage" });
      if (cause === "dispatch") fleet.setState({ tasks: prior.tasks.map((task) => task.id === "T-142"
        ? { ...task, activeDispatchId: target.dispatchId } : task) });
      fleet.setState(prior);
      fireEvent.click(old);
    });
    expect(writes()).toHaveLength(0);
    expect(screen.queryByTestId(confirm)).toBeNull();
    missing("choice");
    expect(inspect()).toBeEnabled();
  });

  if (!turn) {
    it("requires a distinct operation receipt and a fresh list after an unknown cancellation", async () => {
      await open();
      const old = await decide();
      const token = acpFixture({ request: target }, target.generation).review;
      invoke.mockResolvedValueOnce({ ...target, review: token, operationId: token, kind: "terminal", ordinal: 1, status: "accepted" });
      await click(old);
      expect(notice()).toHaveTextContent("could not be confirmed");
      switchTasks();
      expect(notice()).toHaveTextContent("could not be confirmed");
      invoke.mockResolvedValueOnce({ ...acpFixture({ request: target }, target.generation), expiresAtMs: 1 });
      await click(inspect());
      expect(screen.getByText(/list expired/)).toBeVisible();
      missing("choice");
      switchTasks();
      expect(notice()).toHaveTextContent("could not be confirmed");
      await click(inspect());
      expect(control("choice")).toHaveValue("");
      expect(control("cancel")).toBeDisabled();
      missing("notice");
      expect(writes()).toHaveLength(1);
    });
    return;
  }

  it("only a verified read can re-enable personal review after an unconfirmed interruption", async () => {
    await open();
    await click(await decide());
    switchTasks();
    expect(inspect()).toBeDisabled();
    expect(notice()).toHaveTextContent("could not be confirmed");
    const recheck = () => control("interrupt-recheck");
    invoke.mockResolvedValueOnce({ ...running(), dispatchId: "unrelated" });
    await click(recheck());
    expect(inspect()).toBeDisabled();
    expect(recheck()).toBeEnabled();
    expect(screen.queryByTestId(confirm)).toBeNull();
    const complete = deferred();
    await click(recheck());
    expect(recheck()).toBeDisabled();
    await click(recheck());
    expect(calls()).toHaveLength(4);
    act(() => vault.setState({ transitionPending: true }));
    act(() => vault.setState({ transitionPending: false }));
    await complete(running());
    expect(inspect()).toBeDisabled();
    expect(recheck()).toBeEnabled();
    act(() => setLocale("zh-CN"));
    expect(recheck()).toHaveTextContent("重新核对");
    recheck().focus();
    invoke.mockResolvedValueOnce(running());
    await click(recheck());
    expect(inspect()).toBeEnabled();
    expect(inspect()).toHaveFocus();
    missing("interrupt-recheck");
    expect(screen.queryByTestId(confirm)).toBeNull();
    expect(calls().slice(2)).toEqual([foreground, foreground, foreground]);
    expect(writes()).toHaveLength(1);
    await click(await decide());
    expect(writes()).toHaveLength(2);
    expect(writes()[1].answer.review).not.toBe(review);
  });

  it("withdraws a confirmed write when a foreground question appears even for one render batch", async () => {
    await open();
    const old = await decide();
    const { questions } = fleet.getState();
    await act(async () => {
      fleet.setState({ questions: [{ dispatchId: target.dispatchId, id: "q", status: "open", revision: "1",
        taskId: target.taskId, allowedResponders: ["human"], body: "A new choice", createdAtMs: Date.now() }] });
      fleet.setState({ questions });
      fireEvent.click(old);
    });
    expect(writes()).toHaveLength(0);
    expect(screen.queryByTestId(confirm)).toBeNull();
    expect(inspect()).toBeEnabled();
  });
});
