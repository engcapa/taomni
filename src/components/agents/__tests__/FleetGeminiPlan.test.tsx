import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { PairedQuestion, QuestionTarget } from "../../../lib/orchestration/geminiQuestion";
import type { OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetTaskDetail } from "../FleetTaskDetail";
import { FleetGeminiPlan } from "../FleetGeminiPlan";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => undefined) }));
const locale = getLocale();
const source = location.href;
const refresh = vi.fn(async () => undefined);
const key = (name: string) => "fleet-gemini-pending-" + name;
const el = (name: string) => screen.getByTestId(key(name));
const click = (name: string) => fireEvent.click(el(name));
const absent = (name: string) => expect(screen.queryByTestId(key(name))).toBeNull();
const primary = () => screen.getByTestId("fleet-approve-model");
const confirm = () => fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
const actions = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_model_review")
  .map(([, args]) => args.request.followup.action);
const submit = () => invoke.mock.calls.find(([cmd, args]) =>
  cmd === "orchestration_model_review" && args.request.followup.action === "replace")?.[1].request;

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  refresh.mockClear();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  resetOrchestrationStub();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
  setLocale(locale);
  history.replaceState({}, "", source);
});

async function mount(mode = "", pinned = false) {
  history.replaceState({}, "", "/?fleetFixture=gemini-plan&projection=" + mode);
  const sub = await invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
  const task = sub.tasks[0];
  fleet.setState({
    connected: true, loading: false, windowLabel: "main", subscriptionId: sub.subscriptionId, refresh,
    generation: sub.generation, capabilities: sub.capabilities, tasks: sub.tasks, runs: sub.runs,
    selectedTaskId: task.id, page: "feed",
  });
  // A pinned run exercises a stale child even when the parent would follow a fresh store snapshot.
  render(<AppDialogProvider>{pinned
    ? <FleetGeminiPlan task={task} run={sub.runs[0]} generation={sub.generation}
      active={null} setActive={vi.fn()} clearApproval={vi.fn()} />
    : <FleetTaskDetail task={task} annotations={[]} approvals={[]} question={undefined}
      reconciled={false} onDecideApproval={vi.fn()} onAnswerQuestion={vi.fn()} onReconcileUnknown={vi.fn()}
      onStopTask={vi.fn()} onRetryTask={vi.fn()} onAddAnnotation={vi.fn()} onResolveAnnotation={vi.fn()}
      onSendAnnotations={vi.fn()} />
  }</AppDialogProvider>);
  expect(el("read")).toBeEnabled();
  return { taskId: task.id, runId: task.runId, generation: sub.generation,
    revision: task.revision, subscriptionId: sub.subscriptionId };
}

async function inspect() {
  click("read");
  await screen.findByTestId(key("pair"));
  expect(el("read")).toHaveFocus();
}

async function open() {
  await inspect();
  click("discard");
  click("create");
  click("fund");
  click("replace");
  await screen.findByTestId("confirm-dialog-confirm");
}

async function message(text: string) {
  await waitFor(() => expect(el("notice")).toHaveTextContent(text));
}

it("uses the pending plan card, displays untrusted text literally and takes no model approval", async () => {
  const target = await mount();
  fireEvent.click(primary());
  expect(primary()).toBeChecked();
  await inspect();
  expect(primary()).not.toBeChecked();
  expect(primary()).toBeDisabled();
  expect(screen.getByTestId("fleet-plan-approve")).toBeDisabled();
  expect(el("question")).toHaveTextContent("<b>release</b>");
  expect(el("question").querySelector("b")).toBeNull();
  expect(el("pair")).toHaveTextContent("71 bytes");
  expect(el("details")).toHaveTextContent("USD 0.02");
  expect(invoke).toHaveBeenCalledWith("orchestration_model_review", {
    request: { ...target, followup: { action: "review" } },
  });
  expect(el("replace")).toBeDisabled();
  click("discard");
  click("create");
  expect(el("replace")).toBeDisabled();
  click("fund");
  expect(el("replace")).toBeEnabled();
  click("create");
  expect(el("replace")).toBeDisabled();
  click("close");
  expect(el("read")).toHaveFocus();
  expect(primary()).toBeEnabled();
  expect(primary()).not.toBeChecked();
  absent("details");
  await inspect();
  for (const field of ["fund", "create", "discard"]) expect(el(field)).not.toBeChecked();
});

it("returns focus after cancelling the local dialog and sends no write", async () => {
  await mount();
  await open();
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("Both the new plan and the request");
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(el("replace")).toHaveFocus());
  expect(actions()).toEqual(["review"]);
  expect(el("discard")).toBeChecked();
  click("close");
  expect(primary()).toBeEnabled();
});

it("does not submit when the choice proof changes between the confirmation and last read", async () => {
  await mount("changed");
  await open();
  confirm();
  await message("could not be verified");
  expect(actions()).toEqual(["review", "review"]);
  absent("details");
  expect(el("read")).toHaveFocus();
});

it("rejects a missing native writer without claiming cancellation or retrying", async () => {
  const target = await mount();
  await open();
  confirm();
  await message("could not be confirmed");
  expect(actions()).toEqual(["review", "review", "replace"]);
  expect(submit()).toEqual({
    ...target, followup: {
      action: "replace", review: "2".repeat(64), question: fleet.getState().runs[0].objective,
      limitNano: "20000000", cancelPreviousPlan: true, discardPair: true,
      approveNewLimit: true, createNewPlan: true,
    },
  });
  expect(refresh).not.toHaveBeenCalled();
  expect(primary()).not.toBeChecked();
  absent("details");
});

it("reveals no review controls for a different revision", async () => {
  await mount("wrong");
  click("read");
  await message("could not be verified");
  absent("details");
  absent("replace");
  expect(primary()).toBeEnabled();
});

it("does not offer a second replacement for an ordinary pending task", async () => {
  await mount("ordinary");
  click("read");
  await screen.findByTestId(key("ordinary"));
  absent("replace");
  expect(primary()).toBeEnabled();
});

it("shows a separately verified replacement in Chinese without the old question or answer", async () => {
  setLocale("zh-CN");
  await mount("single");
  click("read");
  await screen.findByTestId(key("alone"));
  expect(el("alone")).toHaveTextContent("新计划仅包含本次问题");
  expect(el("details")).toHaveTextContent("0.02 美元");
  expect(primary()).toBeEnabled();
  absent("pair");
  absent("discard");
});

it("removes local review and aborts a dialog on subscription, capability or Vault changes", async () => {
  await mount();
  await open();
  act(() => fleet.setState({ subscriptionId: "sub-new" }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  absent("pair");
  expect(el("read")).toBeEnabled();
  const capabilities = fleet.getState().capabilities;
  act(() => fleet.setState({ capabilities: capabilities.filter((c) => c !== "model.geminiQuestionOnly") }));
  absent("read");
  act(() => fleet.setState({ capabilities }));
  expect(el("read")).toBeEnabled();
  act(() => vault.setState({ state: "locked", securityEpoch: vault.getState().securityEpoch + 1 }));
  absent("read");
  expect(actions()).toEqual(["review"]);
});

it("drops a preview when the owner hides the window and does not retain its acknowledgements", async () => {
  await mount();
  await inspect();
  click("discard");
  const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
  act(() => { document.dispatchEvent(new Event("visibilitychange")); });
  absent("details");
  hidden.mockReturnValue(false);
  act(() => { document.dispatchEvent(new Event("visibilitychange")); });
  await inspect();
  expect(el("discard")).not.toBeChecked();
});

it("cannot map a late review onto a different active task or subscription", async () => {
  await mount();
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementationOnce(async (method: string, args: Record<string, unknown>) => {
    const preview = await invokeOrchestration(method, args);
    await gate;
    return preview;
  });
  click("read");
  expect(el("read")).toBeDisabled();
  act(() => fleet.setState({ selectedTaskId: "different" }));
  await act(async () => { release(); await gate; });
  absent("details");
  absent("read");
  expect(actions()).toEqual(["review"]);
});

async function receipt(target: QuestionTarget, mode: "saved" | "wrong-id" | "wrong-read") {
  const paired = await invokeOrchestration<PairedQuestion>("orchestration_model_review",
    { request: { ...target, followup: { action: "review" } } });
  const { review, limitNano, question, expiresAtMs, provider, model, accountAlias } = paired;
  const nextRunId = "run-" + "d".repeat(32);
  const nextTaskId = "task-" + "e".repeat(32);
  invoke.mockImplementation(async (method: string, args: Record<string, unknown>) => {
    if (method !== "orchestration_model_review") return invokeOrchestration(method, args);
    const r = args.request as QuestionTarget & { followup: { action: string } };
    if (r.followup.action === "replace") return {
      ...target, status: "replaced", review, limitNano, question, expiresAtMs, nextRunId,
      nextTaskId: mode === "wrong-id" ? target.taskId : nextTaskId,
      nextRevision: "1", previousCancelled: true, requiresApproval: true, sharesPair: false,
    };
    if (r.taskId !== nextTaskId) return paired;
    return {
      ...target, runId: nextRunId, taskId: nextTaskId, status: "questionOnly", provider,
      model, accountAlias, limitNano, question, expiresAtMs, previousRunId: target.runId,
      previousTaskId: mode === "wrong-read" ? nextTaskId : target.taskId,
    };
  });
}

it("requires the exact independent result before requesting a fresh subscription", async () => {
  const target = await mount();
  await receipt(target, "saved");
  await open();
  confirm();
  await message("earlier plan was cancelled");
  expect(actions()).toEqual(["review", "review", "replace", "review"]);
  expect(refresh).toHaveBeenCalledOnce();
  expect(primary()).not.toBeChecked();
  absent("details");
});

it("does not follow malformed identifiers in a replacement receipt", async () => {
  const target = await mount();
  await receipt(target, "wrong-id");
  await open();
  confirm();
  await message("could not be confirmed");
  expect(actions()).toEqual(["review", "review", "replace"]);
  expect(refresh).not.toHaveBeenCalled();
});

it("treats a different plan returned by the authoritative read as uncertain", async () => {
  const target = await mount();
  await receipt(target, "wrong-read");
  await open();
  confirm();
  await message("could not be confirmed");
  expect(actions()).toEqual(["review", "review", "replace", "review"]);
  expect(refresh).not.toHaveBeenCalled();
});

it("aborts an unanswered decision on dispatch and never restores the three local choices", async () => {
  await mount();
  const tasks = fleet.getState().tasks;
  await open();
  act(() => fleet.setState({ tasks: tasks.map((task) => ({
    ...task, activeDispatchId: "disp-1", slotHeld: true, attemptCount: 1,
  })) }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  absent("read");
  absent("replace");
  act(() => fleet.setState({ tasks }));
  await inspect();
  for (const name of ["discard", "create", "fund"]) expect(el(name)).not.toBeChecked();
  expect(actions()).toEqual(["review", "review"]);
});

it("clears an old pending review if its base, revision, objective or runtime state changes", async () => {
  await mount("", true);
  const { runs, tasks } = fleet.getState();
  await inspect();
  act(() => fleet.setState({ runs: [{ ...runs[0], baseRef: "other" }] }));
  absent("read");
  act(() => fleet.setState({ runs: [{ ...runs[0], objective: "Other" }] }));
  absent("read");
  act(() => fleet.setState({ runs: [{ ...runs[0], state: "frozen" }] }));
  absent("read");
  act(() => fleet.setState({ runs, tasks: [{ ...tasks[0], revision: "2" }] }));
  absent("read");
  act(() => fleet.setState({ tasks, newRunOpen: true }));
  absent("read");
  act(() => fleet.setState({ newRunOpen: false, settingsOpen: true }));
  absent("read");
  act(() => fleet.setState({ settingsOpen: false, loading: true }));
  absent("read");
  act(() => fleet.setState({ loading: false }));
  expect(el("read")).toBeEnabled();
  absent("details");
  expect(actions()).toEqual(["review"]);
});

it.each(["baseRef", "objective"] as const)("discards the live task dialog and every consent after a %s switch", async (field) => {
  await mount();
  const { runs } = fleet.getState();
  await open();
  act(() => fleet.setState({ runs: [{ ...runs[0], [field]: "Other" }] }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  absent("pair");
  absent("replace");
  absent("details");
  act(() => fleet.setState({ runs }));
  expect(el("read")).toBeEnabled();
  absent("pair");
  absent("replace");
  expect(actions()).toEqual(["review"]);
  await inspect();
  for (const name of ["discard", "create", "fund"]) expect(el(name)).not.toBeChecked();
  expect(el("replace")).toBeDisabled();
  expect(actions()).toEqual(["review", "review"]);
});

function brieflyChange(cause: string) {
  const state = fleet.getState();
  const user = vault.getState();
  switch (cause) {
    case "selection": fleet.setState({ selectedTaskId: "other" }); break;
    case "owner": fleet.setState({ windowLabel: "detached" }); break;
    case "subscription": fleet.setState({ subscriptionId: "temporary" }); break;
    case "permission": fleet.setState({ capabilities: state.capabilities.filter((c) => c !== "model.geminiQuestionOnly") }); break;
    case "dispatch": fleet.setState({ tasks: [{ ...state.tasks[0], activeDispatchId: "disp", attemptCount: 1 }] }); break;
    case "frozen": fleet.setState({ runs: [{ ...state.runs[0], state: "frozen" }] }); break;
    case "objective": fleet.setState({ runs: [{ ...state.runs[0], objective: "Replacement" }] }); break;
    case "page": fleet.setState({ page: "usage" }); break;
    case "loading": fleet.setState({ loading: true }); break;
    case "vault": vault.setState({ transitionPending: true }); break;
    default: throw new Error("Unknown ownership change");
  }
  fleet.setState(state);
  vault.setState(user);
}

it.each(["selection", "owner", "subscription", "permission", "dispatch", "frozen", "objective", "page", "loading", "vault"])(
  "rejects a decision after a brief %s change before React renders", async (cause) => {
    await mount();
    await open();
    const old = screen.getByTestId("confirm-dialog-confirm");
    await act(async () => { brieflyChange(cause); fireEvent.click(old); });
    expect(actions()).toEqual(["review"]);
    expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
    absent("details");
    expect(primary()).toBeEnabled();
    await inspect();
    for (const name of ["discard", "create", "fund"]) expect(el(name)).not.toBeChecked();
    expect(el("replace")).toBeDisabled();
  });

it.each(["empty", "run", "task", "sibling", "dependency", "dependent", "child", "approval", "effect"])(
  "does not expose the Gemini plan review when its %s state conflicts with a single pending question", async (cause) => {
    await mount();
    const { tasks: [task], runs: [run] } = fleet.getState();
    const other = { ...task, id: "another", runId: "other-run" };
    act(() => {
      if (cause === "empty") vault.setState({ state: "empty" });
      if (cause === "run") fleet.setState({ runs: [run, { ...run }] });
      if (cause === "task") fleet.setState({ tasks: [task, { ...task, runId: "other-run" }] });
      if (cause === "sibling") fleet.setState({ tasks: [task, { ...other, runId: task.runId }] });
      if (cause === "dependency") fleet.setState({ tasks: [{ ...task, dependsOn: ["other"] }] });
      if (cause === "dependent") fleet.setState({ tasks: [task, { ...other, dependsOn: [task.id] }] });
      if (cause === "child") fleet.setState({ tasks: [task, { ...other, parentTaskId: task.id }] });
      if (cause === "effect") fleet.setState({ tasks: [{ ...task, operationId: "unresolved" }] });
      if (cause === "approval") fleet.setState({ approvals: [{
        id: "a", runId: run.id, taskId: task.id, dispatchId: "d", state: "denied", targetId: "x",
        revision: "1", personOnly: true, ownerLabel: "main", ownerRevision: 1, preview: {}, previewHash: "h", createdAtMs: 1,
      }] });
    });
    absent("read");
    expect(actions()).toEqual([]);
  });

it("keeps the decision open when unrelated tasks change in a different run", async () => {
  await mount();
  await open();
  const { tasks: [task], runs: [run] } = fleet.getState();
  act(() => fleet.setState({
    runs: [{ ...run }, { ...run, id: "other-run" }],
    tasks: [{ ...task }, { ...task, id: "another", runId: "other-run", dependsOn: ["unrelated"] }],
  }));
  expect(screen.getByTestId("confirm-dialog-confirm")).toBeEnabled();
  confirm();
  await message("could not be confirmed");
  expect(actions()).toEqual(["review", "review", "replace"]);
});

it.each([["initial", 1], ["last", 2], ["receipt", 3], ["verification", 4]] as const)(
  "discards a delayed %s response after transient loss", async (phase, count) => {
    const target = await mount();
    await receipt(target, "saved");
    if (phase !== "initial") await open();
    const invokeNext = invoke.getMockImplementation()!;
    let release!: () => void;
    const gate = new Promise<void>((resolve) => { release = resolve; });
    if (phase === "receipt" || phase === "verification") invoke.mockImplementationOnce(invokeNext);
    if (phase === "verification") invoke.mockImplementationOnce(invokeNext);
    invoke.mockImplementationOnce(async (...args) => { const response = await invokeNext(...args); await gate; return response; });
    await act(async () => { if (phase === "initial") click("read"); else confirm(); });
    const prior = actions();
    expect(prior).toHaveLength(count);
    act(() => brieflyChange("vault"));
    await act(async () => { release(); await gate; });
    absent("details");
    expect(actions()).toEqual(prior);
    expect(refresh).not.toHaveBeenCalled();
    expect(primary()).toBeEnabled();
    await inspect();
    expect(el("replace")).toBeDisabled();
  });

it("keeps the original acknowledgements bound to the amounts actually displayed", async () => {
  const target = await mount();
  const paired = await invokeOrchestration<PairedQuestion>("orchestration_model_review",
    { request: { ...target, followup: { action: "review" } } });
  invoke.mockResolvedValueOnce(paired);
  await open();
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("USD 0.02");
  paired.limitNano = "90000000";
  paired.review = "a".repeat(64);
  invoke.mockResolvedValueOnce({ ...paired });
  confirm();
  await message("could not be verified");
  expect(actions()).toEqual(["review", "review"]);
  expect(submit()).toBeUndefined();
});

it("waits for the submitted replacement on return without showing private data or accepting its late receipt", async () => {
  const target = await mount();
  await receipt(target, "saved");
  await open();
  const invokeNext = invoke.getMockImplementation()!;
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementationOnce(invokeNext).mockImplementationOnce(async (...args) => {
    const result = await invokeNext(...args); await gate; return result;
  });
  await act(async () => { confirm(); });
  act(() => fleet.setState({ selectedTaskId: null }));
  absent("read");
  act(() => fleet.setState({ selectedTaskId: target.taskId }));
  absent("details");
  expect(el("read")).toBeDisabled();
  expect(primary()).toBeDisabled();
  await act(async () => { release(); await gate; });
  expect(actions()).toEqual(["review", "review", "replace"]);
  expect(refresh).not.toHaveBeenCalled();
  expect(el("read")).toBeEnabled();
  expect(primary()).toBeEnabled();
  await inspect();
  expect(el("replace")).toBeDisabled();
});
