import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { branchList, parseBranches } from "../../../lib/orchestration/branchList";
import { planScope } from "../../../lib/orchestration/runPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { branchesFixture } from "../../../stubs/commands/orchestrationBranches";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const lang = getLocale();
const target = { runId: "run-billing-1", taskId: "T-141", dispatchId: "disp-141" };
const request = { action: branchList, ...target, confirmed: true };
const id = (name: string) => "fleet-branches-" + name;
const by = (name: string) => screen.getByTestId(id(name));
const ready = (name: string) => screen.findByTestId(id(name));
const query = (name: string) => screen.queryByTestId(id(name));
const click = (name: string) => fireEvent.click(by(name));
const calls = (command: string) => invoke.mock.calls.flatMap(([cmd, args]) =>
  cmd === "orchestration_request" && args.request.command === command ? [args.request] : []);
const lists = () => calls("domain.execute").filter((call) => call.params.action === branchList);

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=run-tools&branches=1");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(lang);
  window.history.replaceState({}, "", url);
});

async function open(tools = true) {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  if (tools) {
    fireEvent.click(await screen.findByTestId("fleet-run-tools"));
    await ready("read");
  }
}

async function confirm() {
  by("read").focus();
  click("read");
  fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
}

it("requires a fresh disclosure decision, lists only approved names and verifies the exact continuation", async () => {
  await open();
  expect(screen.getByTestId("fleet-branch-read")).toBeEnabled();
  expect(lists()).toHaveLength(0);
  click("read");
  expect(await screen.findByTestId("confirm-dialog-cancel")).toHaveFocus();
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("/qa/projects/branches");
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(by("read")).toHaveFocus());
  expect(lists()).toHaveLength(0);
  await confirm();
  const list = await ready("list");
  expect(list.children).toHaveLength(16);
  expect(by("count")).toHaveTextContent("16 of 19");
  expect(list).toHaveTextContent("feature/docs.v2");
  expect(list).not.toHaveTextContent("taomni/attempt/current");
  expect(lists()[0].params).toEqual(request);
  click("next");
  await waitFor(() => expect(by("count")).toHaveTextContent("19 of 19"));
  expect(by("list").children).toHaveLength(19);
  expect(by("list").querySelector('[aria-current="true"]')).toHaveTextContent("taomni/attempt/current · Current");
  expect(lists()[1].params).toEqual({ ...request, cursor: { offset: 16, proof: "b".repeat(64) } });
  expect(query("next")).toBeNull();
  expect(JSON.stringify(fleet.getState())).not.toContain("feature/docs.v2");
  act(() => setLocale("zh-CN"));
  expect(by("count")).toHaveTextContent("已显示 19 / 19 个本地分支");
  expect(by("list")).toHaveTextContent("当前分支");
  fireEvent.keyDown(by("count"), { key: "Escape", isComposing: true });
  fireEvent.keyDown(by("count"), { key: "Escape", keyCode: 229 });
  expect(by("list")).toBeVisible();
  fireEvent.keyDown(by("count"), { key: "Escape" });
  expect(query("list")).toBeNull();
  expect(by("read")).toHaveFocus();
});

it("clears all earlier names after a changed cursor and requires a new owner decision", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=run-tools&branches=changed");
  await open();
  await confirm();
  await ready("next");
  click("next");
  expect(await ready("error")).toHaveTextContent("Could not verify this branch list");
  expect(query("list")).toBeNull();
  expect(query("next")).toBeNull();
  expect(by("read")).toHaveFocus();
  await confirm();
  expect(await ready("count")).toHaveTextContent("16 of 19");
  expect(lists().at(-1).params).toEqual(request);
});

it("discards a late result after clear, capability removal, window ownership change or Vault relock", async () => {
  await open();
  for (const action of ["clear", "capability", "window", "vault"]) {
    let release!: () => void;
    by("read").focus();
    click("read");
    const ok = await screen.findByTestId("confirm-dialog-confirm");
    invoke.mockImplementationOnce((_cmd, args) => new Promise((resolve) => {
      release = () => resolve(branchesFixture(args.request.params, args.request.requestId));
    }));
    await act(async () => { fireEvent.click(ok); });
    expect(by("read")).toBeDisabled();
    const caps = fleet.getState().capabilities;
    if (action === "clear") click("clear");
    if (action === "capability") act(() => fleet.setState({ capabilities: caps.filter((c) => c !== branchList) }));
    if (action === "window") act(() => fleet.setState({ windowLabel: "detached" }));
    if (action === "vault") act(() => vault.setState({ transitionPending: true, securityEpoch: 17 }));
    await act(async () => release());
    expect(query("list")).toBeNull();
    if (action !== "clear") expect(query("read")).toBeNull();
    if (action === "capability") act(() => fleet.setState({ capabilities: caps }));
    if (action === "window") act(() => fleet.setState({ windowLabel: "main" }));
  }
});

it("forgets the page and confirmation when subscription or capability is revoked between renders", async () => {
  await open();
  await confirm();
  await ready("list");
  const { subscriptionId, capabilities } = fleet.getState();
  act(() => {
    fleet.setState({ subscriptionId: "new" });
    fleet.setState({ subscriptionId });
  });
  expect(query("list")).toBeNull();
  expect(query("next")).toBeNull();
  click("read");
  await screen.findByTestId("confirm-dialog-confirm");
  act(() => {
    fleet.setState({ capabilities: capabilities.filter((value) => value !== branchList) });
    fleet.setState({ capabilities });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  expect(lists()).toHaveLength(1);
  expect(by("read")).toBeEnabled();
});

it("allows non-secret names with an empty profile but retires them across initialization and lock", async () => {
  await open();
  expect(vault.getState().state).toBe("empty");
  await confirm();
  await ready("list");
  fireEvent.change(by("filter"), { target: { value: "release" } });
  act(() => vault.setState({ state: "unlocked" }));
  expect(query("filter")).toBeNull();
  expect(query("list")).toBeNull();
  if (!screen.queryByTestId("fleet-tools-modal")) fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  await ready("read");
  await confirm();
  await ready("list");
  expect(by("filter")).toHaveValue("");
  act(() => vault.setState({ state: "locked" }));
  expect(query("read")).toBeNull();
  expect(query("list")).toBeNull();
  expect(lists()).toHaveLength(2);
});

it("drops a late continuation after a transient lock and discards names on visibility loss", async () => {
  await open();
  await confirm();
  await ready("list");
  let release!: () => void;
  invoke.mockImplementationOnce((_cmd, args) => new Promise((resolve) => {
    release = () => resolve(branchesFixture(args.request.params, args.request.requestId));
  }));
  click("next");
  act(() => {
    vault.setState({ transitionPending: true });
    vault.setState({ transitionPending: false });
  });
  await act(async () => release());
  expect(query("list")).toBeNull();
  await confirm();
  await ready("list");
  const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
  try {
    act(() => { document.dispatchEvent(new Event("visibilitychange")); });
    expect(query("list")).toBeNull();
    expect(query("read")).toBeNull();
  } finally {
    hidden.mockRestore();
    act(() => { document.dispatchEvent(new Event("visibilitychange")); });
  }
  expect(query("list")).toBeNull();
  expect(by("read")).toBeEnabled();
});

it("rejects contradictory success, malformed sequence and unexpected envelope fields", async () => {
  await open();
  for (const invalid of [{ error: {} }, { next: "other" }, { seq: "00" }, { seq: "18446744073709551616" }]) {
    click("read");
    const ok = await screen.findByTestId("confirm-dialog-confirm");
    invoke.mockImplementationOnce(async (_cmd, args) => ({
      ...branchesFixture(args.request.params, args.request.requestId), ...invalid,
    }));
    fireEvent.click(ok);
    await ready("error");
    expect(query("list")).toBeNull();
  }
});

it("distinguishes a filter miss on the loaded page from an absent local branch without another disclosure", async () => {
  await open();
  await confirm();
  await ready("list");
  fireEvent.change(by("filter"), { target: { value: "TOPIC/" } });
  expect(by("matches")).toHaveTextContent("0 matches in 16 loaded names");
  expect(by("count")).toHaveTextContent("Local branch names loaded · 16 of 19");
  expect(by("matches")).toHaveTextContent("More names are available");
  expect(query("list")).toBeNull();
  expect(lists()).toHaveLength(1);
  click("next");
  await waitFor(() => expect(by("matches")).toHaveTextContent("1 match in 19 loaded names"));
  expect(by("matches")).not.toHaveTextContent("More names are available");
  expect(by("list").children).toHaveLength(1);
  expect(by("list")).toHaveTextContent("topic/review");
  expect(by("filter")).toHaveValue("TOPIC/");
  expect(lists()[1].params).toEqual({ ...request, cursor: { offset: 16, proof: "b".repeat(64) } });
  expect(JSON.stringify(fleet.getState())).not.toContain("TOPIC/");
  act(() => setLocale("zh-CN"));
  fireEvent.change(by("filter"), { target: { value: "taomni/" } });
  expect(by("list").querySelector('[aria-current="true"]')).toHaveTextContent("当前分支");
  expect(by("matches")).toHaveTextContent("已加载 19 个分支名，匹配 1 个");
  expect(by("count")).toHaveTextContent("已加载 19 / 19 个本地分支名");
  fireEvent.keyDown(by("filter"), { key: "Escape", keyCode: 229 });
  expect(by("filter")).toHaveValue("taomni/");
  fireEvent.keyDown(by("filter"), { key: "Escape" });
  expect(query("filter")).toBeNull();
  expect(query("list")).toBeNull();
  expect(by("read")).toHaveFocus();
  await confirm();
  await ready("list");
  expect(by("filter")).toHaveValue("");
});

it("rejects partial, substituted or unsafe projections even when the current-page counts look plausible", () => {
  const initial = branchesFixture(request, "x").result!;
  const first = parseBranches(initial, target)!;
  expect(first.entries).toHaveLength(16);
  const continuation = branchesFixture({ ...request, cursor: first.next }, "y").result!;
  expect(parseBranches(continuation, target, first)?.entries).toHaveLength(19);
  for (const name of ["git/secret/key", "feature/.hidden", "feature/api.key", "taomni/attempt/another", "../outside",
    "feature/ghp_123456789abcdef", "main.lock", "feature/unsafe\u202ename", "-option", "zz/\nwrong", "z/".repeat(18)]) {
    const frame = { ...initial, entries: [{ name, current: false }, ...initial.entries.slice(1)] };
    expect(parseBranches(frame, target)).toBeNull();
  }
  for (const patch of [
    { dispatchId: "other" }, { total: 1025 }, { offset: 16 }, { next: null }, { review: "" },
    { entries: initial.entries.slice(1) }, { ref: "refs/heads/exposed" },
    { next: { offset: 16, proof: initial.review } },
  ]) expect(parseBranches({ ...initial, ...patch }, target)).toBeNull();
  for (const patch of [
    { review: "1".repeat(64) }, { offset: 0 }, { total: 18 },
    { entries: continuation.entries.map((r) => ({ ...r, current: false })) },
    { entries: continuation.entries.map((r) => ({ ...r, oid: "a".repeat(40) })) },
    { entries: [...continuation.entries].reverse() }, { entries: initial.entries.slice(0, 3) },
  ]) expect(parseBranches({ ...continuation, ...patch }, target, first)).toBeNull();
});

it("does not disclose a result under a mismatched request receipt or a broader permission", async () => {
  await open();
  click("read");
  const ok = await screen.findByTestId("confirm-dialog-confirm");
  invoke.mockResolvedValueOnce(branchesFixture(request, "wrong"));
  fireEvent.click(ok);
  await ready("error");
  expect(query("list")).toBeNull();
  const { tasks } = fleet.getState();
  act(() => fleet.setState({ tasks: tasks.map((task) => task.id === target.taskId
    ? { ...task, requestedScope: ["worktree:read", "worktree:write", branchList] } : task) }));
  expect(query("read")).toBeNull();
});

async function plan() {
  await open(false);
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  const field = (name: string) => screen.getByTestId("fleet-new-run-" + name);
  await screen.findByTestId("fleet-new-run-modal");
  const request = screen.getByTestId("fleet-request-branches");
  expect(request).toBeDisabled();
  fireEvent.change(field("project"), { target: { value: "/qa/repository" } });
  fireEvent.change(field("objective"), { target: { value: "Inspect names" } });
  fireEvent.click(request);
  expect(field("scope")).toBeDisabled();
  expect(screen.getByTestId("fleet-request-file-stat")).toBeDisabled();
  expect(screen.getByTestId("fleet-plan-scope")).toHaveTextContent(branchList);
  fireEvent.change(field("project"), { target: { value: "/qa/different" } });
  expect(request).not.toBeChecked();
  fireEvent.click(request);
  fireEvent.click(field("submit"));
  const approve = await screen.findByTestId("fleet-approve-branches");
  expect(approve).not.toBeChecked();
  expect(calls("run.plan")[0].params.requestedScope).toEqual(["worktree:read", branchList]);
  return approve;
}

it("requires a fresh plan decision after transient subscription or branch grant loss", async () => {
  fireEvent.click(await plan());
  const { capabilities, subscriptionId } = fleet.getState();
  const apply = screen.getByTestId("fleet-plan-approve");
  expect(apply).toBeEnabled();
  act(() => {
    fleet.setState({ subscriptionId: "replacement" });
    fleet.setState({ subscriptionId });
    fireEvent.click(apply);
  });
  expect(calls("run.approve")).toHaveLength(0);
  expect(screen.getByTestId("fleet-approve-branches")).not.toBeChecked();
  fireEvent.click(screen.getByTestId("fleet-approve-branches"));
  act(() => {
    fleet.setState({ capabilities: capabilities.filter((value) => value !== branchList) });
    fleet.setState({ capabilities });
  });
  expect(screen.getByTestId("fleet-plan-approve")).toBeDisabled();
});

it("does not accept a contradictory branch approval envelope or refresh the plan as confirmed", async () => {
  fireEvent.click(await plan());
  const runId = fleet.getState().tasks.find((v) => v.planOnly)!.runId;
  invoke.mockImplementation(async (cmd, args) => args?.request?.command === "run.approve"
    ? { ok: true, requestId: args.request.requestId, seq: "1", next: "observe_run", error: {},
      result: { runId, decision: "approve", affectedTasks: 1, branchListApproved: true } }
    : invokeOrchestration(cmd, args));
  await act(async () => { fireEvent.click(screen.getByTestId("fleet-plan-approve")); });
  expect(calls("run.approve")).toHaveLength(1);
  expect(fleet.getState().error).toBe("orch.error.branchListReceiptMissing");
  expect(screen.getByTestId("fleet-plan-approve")).toBeDisabled();
});

it("requires separate personal approval and rejects an unbound success receipt", async () => {
  const approve = await plan();
  const apply = screen.getByTestId("fleet-plan-approve");
  expect(apply).toBeDisabled();
  fireEvent.click(approve);
  expect(apply).toBeEnabled();
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("fleet-approve-branches")).toBeNull();
  act(() => vault.setState({ transitionPending: false, securityEpoch: 7 }));
  const again = screen.getByTestId("fleet-approve-branches");
  expect(again).not.toBeChecked();
  fireEvent.click(again);
  const task = fleet.getState().tasks.find((v) => v.planOnly)!;
  invoke.mockResolvedValueOnce({ ok: true, result: { runId: task.runId, decision: "approve", affectedTasks: 1 } });
  await act(async () => { fireEvent.click(screen.getByTestId("fleet-plan-approve")); });
  expect(fleet.getState().error).toBe("orch.error.branchListReceiptMissing");
  expect(screen.getByTestId("fleet-plan-approve")).toBeDisabled();
});

it("sends only the reviewed repository, base and read scope for the single planned task", async () => {
  fireEvent.click(await plan());
  fireEvent.click(screen.getByTestId("fleet-plan-approve"));
  await waitFor(() => expect(calls("run.approve")).toHaveLength(1));
  expect(calls("run.approve")[0].params).toMatchObject({
    expectedProjectId: "/qa/different", expectedBaseRef: "main", decision: "approve",
    approvedScope: ["worktree:read", branchList],
  });
  await waitFor(() => expect(screen.queryByTestId("fleet-approve-branches")).toBeNull());
  expect(lists()).toEqual([]);
});

it("cannot request the extension in unrelated plans or without the main-window capability", () => {
  const input = { leadAgent: "Claude Code", projectId: "/qa/demo", baseRef: "main", objective: "Inspect", requestBranches: true };
  const context = { capabilities: ["run.plan", "run.tools", branchList], windowLabel: "main", acpV2Peer: null, ptyPresets: [] };
  expect(planScope(input, context)).toEqual(["worktree:read", branchList]);
  expect(planScope({ ...input, requestDirectory: true }, context)).toBeNull();
  const both = { ...context, capabilities: [...context.capabilities, "llm.chat"] };
  expect(planScope({ ...input, workspaceAction: "llm.chat" }, both)).toBeNull();
  expect(planScope({ ...input, requestBranches: false, workspaceAction: "llm.chat" }, both))
    .toEqual(["worktree:read", "llm.chat"]);
  expect(planScope({ ...input, allowWrite: true }, context)).toBeNull();
  expect(planScope({ ...input, projectId: "not-local" }, context)).toBeNull();
  expect(planScope({ ...input, leadAgent: "Taomni Built-in" }, context)).toBeNull();
  expect(planScope(input, { ...context, windowLabel: "detached" })).toBeNull();
  expect(planScope(input, { ...context, capabilities: ["run.plan", "run.tools"] })).toBeNull();
});
