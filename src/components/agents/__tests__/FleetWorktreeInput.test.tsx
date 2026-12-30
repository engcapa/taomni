import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  inputAcknowledged, inputDecision, inputGrant, inputTarget, inspectInput, listInputs, sameInput, type InputTarget,
} from "../../../lib/orchestration/worktreeInput";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = location.href;
const originalLocale = getLocale();
const item = (name: string) => screen.getByTestId("fleet-input-" + name);
const find = (name: string) => screen.findByTestId("fleet-input-" + name);
const click = (name: string) => fireEvent.click(item(name));
const plan = (name: string) => screen.getByTestId("fleet-plan-" + name);
const button = () => plan("approve");
const task = "T-141";
const target = () => inputTarget(fleet.getState(), vault.getState(), task)!;
const send = "orchestration_workspace_job";
const manifest = "a".repeat(64);
const text = "Local demo sample\nKeep this public.";
const actions = () => invoke.mock.calls.flatMap(([cmd, args]) =>
  cmd === send && args.request.input ? [args.request.input] : []);
const approvals = () => invoke.mock.calls.flatMap(([cmd, args]) =>
  cmd === "orchestration_request" && args.request.command === "run.approve" ? [args.request.params] : []);

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  vault.setState({ state: "unlocked", transitionPending: false, requiresUnlock: false });
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  vi.stubGlobal("crypto", webcrypto);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  setLocale(originalLocale);
  window.history.replaceState({}, "", url);
});

async function open(query = "") {
  history.replaceState({}, "", "/?fleetFixture=worktree-input" + query);
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-" + task));
  await find("list");
}

async function choose(index = 0) {
  click("list");
  fireEvent.change(await find("choice"), { target: { value: String(index) } });
  click("read-consent");
}

async function preview(index = 0) {
  await choose(index);
  click("read");
  await find("text");
}

it("keeps file sharing optional and limits it to the main read-only analysis plan", async () => {
  await open();
  expect(actions()).toEqual([]);
  expect(button()).toBeEnabled();
  fireEvent.change(plan("grant"), { target: { value: "edit" } });
  expect(screen.queryByTestId("fleet-input")).toBeNull();
  fireEvent.change(plan("grant"), { target: { value: "read" } });
  expect(item("list")).toBeEnabled();
  const s = fleet.getState();
  const v = vault.getState();
  expect(target()).toMatchObject({ taskId: task, agentId: "Claude Code", projectId: "/qa/projects/analysis" });
  for (const drift of [
    { windowLabel: "mobile" }, { connected: false }, { loading: true }, { subscriptionId: null },
    { selectedTaskId: "T-142" }, { capabilities: [] }, { tasks: s.tasks.slice(1) },
    { runs: s.runs.map((r) => ({ ...r, baseRef: "main\n" })) },
    ...[{ attemptCount: 1 }, { activeDispatchId: "live" }, { planOnly: false }, { requestedScope: ["worktree:read"] }]
      .map((changes) => ({ tasks: s.tasks.map((row) => row.id === "T-143" ? { ...row, ...changes } : row) })),
  ]) expect(inputTarget({ ...s, ...drift }, v, task)).toBeUndefined();
  expect(inputTarget(s, { ...v, requiresUnlock: true }, task)).toBeUndefined();
  fireEvent.click(screen.getByTestId("fleet-task-item-T-142"));
  expect(screen.queryByTestId("fleet-input")).toBeNull();
  expect(actions()).toEqual([]);
});

it("lists names before opening and changing the selected name clears consent", async () => {
  await open();
  click("list");
  expect(await find("choice")).toHaveFocus();
  expect(item("catalog")).toHaveTextContent("local.sample");
  expect(item("catalog")).toHaveTextContent("other.example");
  expect(item("read-consent")).toBeDisabled();
  expect(item("read")).toBeDisabled();
  expect(plan("grant")).toBeDisabled();
  expect(button()).toBeDisabled();
  fireEvent.change(item("choice"), { target: { value: "0" } });
  click("read-consent");
  expect(item("read")).toBeEnabled();
  fireEvent.change(item("choice"), { target: { value: "1" } });
  expect(item("read-consent")).not.toBeChecked();
  expect(item("read")).toBeDisabled();
  expect(actions()).toEqual([{ type: "list" }]);
  click("read-consent");
  click("read");
  expect((await find("text")).textContent).toBe("第二份公开样例\nmode = offline");
  expect(item("text")).toHaveFocus();
  expect(item("details")).toHaveTextContent("other.example");
  expect(item("details")).toHaveTextContent("SHA-256");
  expect(actions()[1]).toEqual({ type: "read", confirmed: true, manifest, index: 1 });
  expect(button()).toBeDisabled();
  click("confirm");
  expect(button()).toBeDisabled();
  click("public");
  expect(button()).toBeEnabled();
  click("confirm");
  expect(button()).toBeDisabled();
  click("clear");
  expect(actions().at(-1)).toEqual({ type: "dismiss", review: expect.any(String) });
  expect(item("list")).toHaveFocus();
  expect(button()).toBeEnabled();
  expect(approvals()).toEqual([]);
  expect(screen.queryByTestId("fleet-input-text")).toBeNull();
});

it("sends only a single bound approval, and clears a refused selection without replay", async () => {
  await open();
  await preview();
  expect(item("text").textContent).toBe(text);
  expect(JSON.stringify(fleet.getState())).not.toContain("Local demo sample");
  click("public");
  expect(button()).toBeDisabled();
  click("confirm");
  fireEvent.click(button());
  expect(await find("error")).toHaveTextContent("could not be confirmed");
  expect(screen.queryByTestId("fleet-input-text")).toBeNull();
  expect(button()).toBeDisabled();
  expect(approvals()).toEqual([{
    runId: "run-billing-1", decision: "approve", expectedProjectId: "/qa/projects/analysis",
    expectedBaseRef: "main", approvedScope: ["worktree:read"],
    worktreeInput: { confirmed: true, public: true, manifest, index: 0, taskId: task,
      review: expect.any(String), sha256: expect.stringMatching(/^[0-9a-f]{64}$/) },
  }]);
  expect(actions().at(-1)).toEqual({ type: "dismiss", review: approvals()[0].worktreeInput.review });
  click("clear");
  expect(button()).toBeEnabled();
  expect(approvals()).toHaveLength(1);
});

it.each(["changed", "noSamples"])("leaves automatic sharing disabled for %s", async (flag) => {
  await open("&" + flag + "=1");
  if (flag === "changed") {
    await choose();
    click("read");
    expect(await find("error")).toHaveTextContent("could not be verified");
  } else {
    click("list");
    expect(await find("empty")).toHaveTextContent("no supported public samples");
    expect(actions()).toEqual([{ type: "list" }]);
  }
  expect(item("clear")).toHaveFocus();
  expect(button()).toBeDisabled();
  expect(screen.queryByTestId("fleet-input-confirm")).toBeNull();
  click("clear");
  expect(item("list")).toHaveFocus();
  expect(button()).toBeEnabled();
  expect(approvals()).toEqual([]);
});

it.each(["cancel", "authority", "subscription", "task", "unmount"])("drops a late preview after %s", async (reason) => {
  await open();
  await choose();
  const original = target();
  let finish!: () => void;
  invoke.mockImplementationOnce((name, args) => new Promise((resolve) => {
    finish = () => resolve(invokeOrchestration(name, args));
  }));
  click("read");
  expect(item("pending")).toHaveTextContent("reading");
  expect(button()).toBeDisabled();
  if (reason === "cancel") click("clear");
  if (reason === "authority") act(() => vault.setState({ securityEpoch: original.epoch + 1, state: "locked" }));
  if (reason === "subscription") act(() => fleet.setState({ subscriptionId: "other" }));
  if (reason === "task") fireEvent.click(screen.getByTestId("fleet-task-item-T-143"));
  if (reason === "unmount") cleanup();
  await act(async () => { finish(); });
  await waitFor(() => expect(actions().at(-1)?.type).toBe("dismiss"));
  const request = invoke.mock.calls.filter(([cmd]) => cmd === send).at(-1)![1].request;
  expect(request.subscriptionId).toBe(original.subscriptionId);
  expect(request.taskId).toBe(task);
  expect(screen.queryByTestId("fleet-input-text")).toBeNull();
  expect(approvals()).toEqual([]);
});

it("revokes a live preview on lock and never reuses its disclosures on another generation", async () => {
  await open();
  await preview();
  click("public");
  click("confirm");
  const original = target();
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("fleet-input-text")).toBeNull();
  expect(actions().at(-1)?.type).toBe("dismiss");
  act(() => vault.setState({ transitionPending: false, securityEpoch: 55 }));
  // Unlocking refreshes the private capability subscription asynchronously.
  await find("list");
  expect(target()).toMatchObject({ taskId: task, epoch: 55 });
  expect(sameInput(original, target())).toBe(false);
  await preview();
  expect(item("public")).not.toBeChecked();
  expect(item("confirm")).not.toBeChecked();
  act(() => fleet.setState({ generation: "new" }));
  expect(screen.queryByTestId("fleet-input-text")).toBeNull();
  expect(actions().filter((action) => action.type === "dismiss")).toHaveLength(2);
});

it("withdraws a timed out decision before a click can select an ordinary launch", async () => {
  await open();
  await preview();
  click("public");
  click("confirm");
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(Date.now() + 125000);
  fireEvent.click(button());
  expect(approvals()).toEqual([]);
  act(() => fleet.setState({ tasks: [...fleet.getState().tasks] }));
  expect(item("error")).toHaveTextContent("expired");
  expect(actions().at(-1)?.type).toBe("dismiss");
  expect(button()).toBeDisabled();
});

async function decision() {
  const owner = target();
  const catalog = await listInputs(owner);
  const reviewed = await inspectInput(owner, catalog, 0);
  expect(inputDecision(reviewed, true, false)).toBeUndefined();
  return inputDecision(reviewed, true, true)!;
}

function reply(grant: Awaited<ReturnType<typeof decision>>["grant"]) {
  const { index, taskId, sha256, manifest } = grant;
  return { runId: "run-billing-1", decision: "approve", affectedTasks: 3,
    worktreeInput: { index, taskId, sha256, manifest, copied: false, status: "approved" } };
}

it("accepts one unchanged approval without claiming delivery or persisting the body", async () => {
  await open();
  await preview();
  click("public");
  click("confirm");
  const refresh = vi.fn(async () => {});
  act(() => fleet.setState({ refresh }));
  invoke.mockImplementationOnce(async (_name, args) => ({
    ok: true, requestId: args.request.requestId, result: reply(args.request.params.worktreeInput),
  }));
  await act(async () => { fireEvent.click(button()); });
  expect(refresh).toHaveBeenCalledTimes(1);
  expect(approvals()).toHaveLength(1);
  expect(fleet.getState().error).toBeFalsy();
  expect(JSON.stringify(approvals())).not.toContain("local.sample");
  expect(JSON.stringify(fleet.getState())).not.toContain("Local demo sample");
  expect(screen.queryByTestId("fleet-input-text")).toBeNull();
  expect(actions().map((v) => v.type)).toEqual(["list", "read"]);
});

it("declines altered catalogs, receipts and bodies, including equal byte substitution", async () => {
  await open();
  const owner = target();
  const catalog = await listInputs(owner);
  const { generation, taskId, runId, subscriptionId, revision } = owner;
  const envelope = { generation, taskId, runId, subscriptionId, revision };
  for (const diff of [
    { manifest: "0".repeat(64) }, { commit: "b".repeat(39) }, { agentId: "Codex" }, { projectId: "/other" },
    { files: ["../local.sample"] }, { files: [".env"] }, { files: ["private_key.sample"] },
    { files: ["a.example", "A.example"] }, { files: ["x.txt"] }, { text }, { limitBytes: 32768 },
  ]) {
    invoke.mockResolvedValueOnce({ ...envelope, result: { status: "list", catalog: { ...catalog, ...diff } } });
    await expect(listInputs(owner)).rejects.toThrow();
  }
  const good = await inspectInput(owner, catalog, 0);
  const { target: bound, ...original } = good;
  expect(sameInput(owner, bound)).toBe(true);
  for (const diff of [
    { catalog: { ...catalog, files: ["other.example", "local.sample"] } }, { status: "done" }, { bytes: good.bytes - 1 },
    { index: 1 }, { text: "X" + text.slice(1) }, { text: "\u200e" + text }, { sha256: "1".repeat(64) },
    { expiresAtMs: Date.now() - 1000 }, { expiresAtMs: Date.now() + 180000 }, { extra: "hidden" },
  ]) {
    const n = actions().filter((v) => v.type === "dismiss").length;
    invoke.mockResolvedValueOnce({ ...envelope, result: { ...original, ...diff } });
    await expect(inspectInput(owner, catalog, 0)).rejects.toThrow();
    expect(actions().filter((v) => v.type === "dismiss")).toHaveLength(n + 1);
  }
  for (const drift of [{ generation: "other" }, { subscriptionId: "other" }, { taskId: "x" }, { revision: "0" }]) {
    invoke.mockResolvedValueOnce({ ...envelope, ...drift, result: original });
    await expect(inspectInput(owner, catalog, 0)).rejects.toThrow();
  }
  expect(approvals()).toHaveLength(0);
});

it("pins task, plan fields, subscription, Vault epoch and the original grant at both store boundaries", async () => {
  await open();
  const input = await decision();
  const g = input.grant;
  const ack = reply(g);
  expect(inputAcknowledged(input, ack)).toBe(true);
  expect(inputGrant(input, target())).toEqual(g);
  for (const key of Object.keys(input.target) as (keyof InputTarget)[]) {
    const other = { ...input.target, [key]: "wrong" };
    expect(sameInput(input.target, other)).toBe(false);
    expect(inputGrant(input, other)).toBeUndefined();
  }
  for (const patch of [
    { runId: "other" }, { decision: "cancel" }, { affectedTasks: 1 }, { extra: true },
    ...[{ copied: true }, { index: 1 }, { manifest: "e".repeat(64) }, { taskId: "T-142" },
      { status: "copied" }, { text }].map((v) => ({ worktreeInput: { ...ack.worktreeInput, ...v } })),
  ]) expect(inputAcknowledged(input, { ...ack, ...patch })).toBe(false);
  const { runId, projectId, baseRef } = input.target;
  const approve = fleet.getState().approvePlan;
  for (const scope of [["worktree:write"], ["worktree:read", "worktree:write"], []]) {
    expect(await approve(runId, "approve", projectId, baseRef, scope, undefined, undefined, input)).toBe(false);
  }
  act(() => vault.setState({ securityEpoch: input.target.epoch + 1 }));
  expect(await approve(runId, "approve", projectId, baseRef, ["worktree:read"], undefined, undefined, input)).toBe(false);
  expect(approvals()).toEqual([]);
});

it.each(["missing", "cancelled", "wrong", "replaced"])("blocks another launch after a %s receipt", async (fault) => {
  await open();
  await preview();
  click("confirm");
  click("public");
  invoke.mockImplementationOnce(async (_name, { request }) => {
    if (fault === "missing") throw new Error("no reply");
    const result = reply(request.params.worktreeInput);
    if (fault === "wrong") result.worktreeInput.copied = true;
    if (fault === "cancelled") result.decision = "cancel";
    if (fault === "replaced") fleet.setState({ subscriptionId: "different-owner" });
    return { ok: true, requestId: request.requestId, result };
  });
  await act(async () => { fireEvent.click(button()); });
  expect(fleet.getState().error).toBe("orch.error.inputReceiptMissing");
  expect(button()).toBeDisabled();
  expect(screen.queryByTestId("fleet-input-text")).toBeNull();
  expect(await fleet.getState().approvePlan("run-billing-1", "approve", "/qa/projects/analysis", "main", ["worktree:read"])).toBe(false);
  expect(approvals()).toHaveLength(1);
});

it("uses the shared keyboard picker above twelve options and leaves the original selection on Escape", async () => {
  await open();
  const owner = target();
  const catalog = await listInputs(owner);
  const { generation, taskId, runId, subscriptionId, revision } = owner;
  const files = Array.from({ length: 12 }, (_, i) => "test-" + i + ".sample");
  invoke.mockResolvedValueOnce({ generation, taskId, runId, subscriptionId, revision,
    result: { status: "list", catalog: { ...catalog, files } } });
  click("list");
  const select = await find("choice");
  expect(select).toHaveAttribute("role", "combobox");
  expect(select).toHaveFocus();
  fireEvent.keyDown(select, { key: "ArrowDown" });
  fireEvent.keyDown(select, { key: "End" });
  fireEvent.keyDown(select, { key: "Escape" });
  expect(item("read-consent")).toBeDisabled();
  expect(item("read")).toBeDisabled();
  expect(screen.queryByRole("listbox")).toBeNull();
  expect(select).toHaveFocus();
});

it("does not steal focus from an unrelated control when the listing arrives", async () => {
  await open();
  let finish!: () => void;
  invoke.mockImplementationOnce((name, args) => new Promise((resolve) => {
    finish = () => resolve(invokeOrchestration(name, args));
  }));
  click("list");
  plan("cancel").focus();
  await act(async () => { finish(); });
  expect(item("choice")).toBeEnabled();
  expect(plan("cancel")).toHaveFocus();
});
