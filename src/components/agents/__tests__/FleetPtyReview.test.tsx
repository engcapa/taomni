import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { readPtyPresets, validPrompt } from "../../../lib/orchestration/ptyReview";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { ptyFixture, ptyPreset } from "../../../stubs/commands/orchestrationAccounts";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const command = "orchestration_pty_review";
const request = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const actions = () => invoke.mock.calls.filter(([c]) => c === command);
const control = (id: string) => screen.getByTestId("fleet-pty-" + id);
const query = (id: string) => screen.queryByTestId("fleet-pty-" + id);
const input = (id: string, value: string) => fireEvent.change(screen.getByTestId("fleet-new-run-" + id), { target: { value } });
const frame = () => ptyFixture({ request }, request.generation);
const base = { ...request, peerRef: ptyPreset.peerRef, maxInputs: 1, agentId: "pty:aider", review: "c".repeat(64), version: ptyPreset.version };

function requestedPrompt() {
  const reply = frame();
  expect(reply).toMatchObject({ ...base, status: "waiting", canSend: true });
  if (!("prompt" in reply) || typeof reply.prompt !== "string") {
    throw new Error("The original PTY review must include its proposed input");
  }
  expect(reply.prompt).toBe("Explain the public example");
  return reply.prompt;
}

beforeEach(async () => {
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  window.history.replaceState({}, "", "/?fleetFixture=pty-review");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await screen.findByTestId("fleet-pty-read");
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function read() {
  fireEvent.click(control("read"));
  await screen.findByTestId("fleet-pty-tail");
}

it("reviews an exact text snapshot and never sends the prompt on Escape or without a fresh receipt", async () => {
  expect(actions()).toHaveLength(0);
  await read();
  expect(control("tail")).toHaveTextContent("Disposable PTY output");
  expect(control("prompt")).toHaveTextContent("Explain the public example");
  expect(control("size")).toHaveTextContent("123 bytes");
  expect(control("size")).toHaveTextContent("Status hints 1");
  expect(query("shell-hint")).toBeNull();
  expect(query("accept")).toBeNull();
  control("send").focus();
  fireEvent.click(control("send"));
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent(requestedPrompt());
  const cancel = screen.getByTestId("confirm-dialog-cancel");
  expect(cancel).toHaveFocus();
  await act(async () => { fireEvent.keyDown(cancel, { key: "Escape" }); });
  expect(actions()).toHaveLength(1);
  expect(control("send")).toHaveFocus();
  fireEvent.click(control("send"));
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-confirm")); });
  expect(control("status")).toHaveTextContent("Input delivery is uncertain");
  expect(query("send")).toBeNull();
  expect(actions()[1][1]).toEqual({ request: { ...request, answer: {
    confirmed: true, action: "send", review: base.review,
  } } });
  expect(JSON.stringify(fleet.getState())).not.toContain("Disposable PTY output");
  fireEvent.click(screen.getByTestId("fleet-task-item-T-142"));
  await read();
  expect(control("status")).toHaveTextContent("exited with code 2");
  expect(control("status")).toHaveTextContent("Success requires exit code 0");
  expect(control("accept")).toBeDisabled();
  expect(control("fail")).toBeEnabled();
  act(() => setLocale("zh-CN"));
  expect(control("status")).toHaveTextContent("退出码为 2");
  expect(control("status")).toHaveTextContent("退出码为 0 才能报告成功");
  expect(control("fail")).toHaveAccessibleDescription(/退出码为 0 才能报告成功/);
});

it("returns focus on cancellation and needs the original session's result receipt after a clean exit", async () => {
  fireEvent.click(screen.getByTestId("fleet-task-item-T-143"));
  await read();
  expect(control("status")).toHaveTextContent("exited with code 0");
  expect(control("tail")).toHaveTextContent("Disposable analysis");
  expect(control("accept")).toBeEnabled();
  control("accept").focus();
  fireEvent.click(control("accept"));
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("T-143");
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-cancel")); });
  expect(control("accept")).toHaveFocus();
  expect(actions()).toHaveLength(1);
  fireEvent.click(control("accept"));
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-confirm")); });
  expect(actions().at(-1)?.[1].request).toMatchObject({
    taskId: "T-143", dispatchId: "disp-143", answer: { action: "accept" },
  });
  expect(control("status")).toHaveTextContent("could not be verified");
  expect(query("accept")).toBeNull();
  fireEvent.click(screen.getByTestId("fleet-task-item-T-145"));
  expect(query("review")).toBeNull();
});

it("keeps OS write, exit and the human report distinct", async () => {
  await read();
  fireEvent.click(control("send"));
  invoke.mockResolvedValueOnce({ ...base, status: "written", ordinal: 1, operationId: "10000000-0000-4000-8000-000000000000" });
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-confirm")); });
  expect(control("status")).toHaveTextContent("written once");
  expect(query("prompt")).toBeNull();
  const exited = { ...frame(), writtenCount: 1, status: "exited", canSend: false, prompt: null, written: true,
    canAccept: true, exitCode: 0, text: "Output for manual review" };
  invoke.mockResolvedValueOnce(exited);
  await read();
  expect(control("accept")).toBeEnabled();
  fireEvent.click(control("accept"));
  invoke.mockResolvedValueOnce({ ...base, writtenCount: 1, status: "reportAccepted", outcome: "failed" });
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-confirm")); });
  expect(control("status")).toHaveTextContent("could not be verified");
  invoke.mockResolvedValueOnce(exited);
  await read();
  fireEvent.click(control("accept"));
  invoke.mockResolvedValueOnce({ ...base, writtenCount: 1, status: "reportAccepted", outcome: "succeeded" });
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-confirm")); });
  expect(control("status")).toHaveTextContent("Waiting for settlement");
  expect(actions().at(-1)?.[1].request.answer).toEqual({ action: "accept", confirmed: true, review: base.review });
});

it("keeps the program's command-end signal separate from a supervised exit and clears it on lock", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=pty-review&shellHint=1");
  await read();
  expect(control("shell-hint")).toHaveTextContent("Last recognized shell hint (1) · command ended");
  expect(control("shell-hint")).toHaveTextContent("cannot confirm readiness for input or process exit");
  expect(control("status")).toHaveTextContent("Waiting for you");
  expect(control("status")).toHaveAccessibleDescription(control("shell-hint").textContent ?? "");
  expect(query("accept")).toBeNull();
  expect(query("fail")).toBeNull();
  expect(actions()).toHaveLength(1);
  expect(JSON.stringify(fleet.getState())).not.toContain("commandEnd");
  act(() => setLocale("zh-CN"));
  expect(control("shell-hint")).toHaveTextContent("第 1 条）· 命令结束");
  expect(control("shell-hint")).toHaveTextContent("未经核实");
  act(() => vault.setState({ transitionPending: true }));
  expect(query("shell-hint")).toBeNull();
  expect(query("send")).toBeNull();
  expect(actions()).toHaveLength(1);
});

it("names only fixed phases and drops the prior screen on malformed or overdisclosing hints", async () => {
  for (const [phase, label] of [
    ["promptStart", "prompt started"], ["commandStart", "command input started"],
    ["outputStart", "command output started"], ["commandEnd", "command ended"],
  ]) {
    invoke.mockResolvedValueOnce({ ...frame(), hints: 5, shellHint: { phase, ordinal: 2 } });
    await act(async () => { fireEvent.click(control("read")); });
    expect(control("shell-hint")).toHaveTextContent("hint (2) · " + label);
    expect(control("size")).toHaveTextContent("Status hints 5");
  }
  const valid = { phase: "outputStart", ordinal: 1 };
  for (const shellHint of [
    null, undefined, [], "commandEnd", {}, { ordinal: 1 }, { phase: "commandEnd" },
    { ...valid, phase: "ready" }, { ...valid, phase: "toString" }, { ...valid, raw: "secret" },
    { ...valid, exitCode: 0 }, ...[0, -1, 1.5, "1", 2, NaN, Infinity].map((ordinal) => ({ ...valid, ordinal })),
  ]) {
    invoke.mockResolvedValueOnce({ ...frame(), shellHint });
    await act(async () => { fireEvent.click(control("read")); });
    expect(control("status")).toHaveTextContent("could not be verified");
    expect(query("shell-hint")).toBeNull();
    expect(query("tail")).toBeNull();
    expect(query("send")).toBeNull();
    expect(query("accept")).toBeNull();
  }
  await read();
  expect(query("shell-hint")).toBeNull();
  expect(actions().some(([, args]) => args.request.answer)).toBe(false);
});

it("discards crossed and unsafe views before rendering terminal text", async () => {
  for (const invalid of [
    { taskId: "another" }, { dispatchId: "other" }, { version: "wrong" }, { agentId: "pty:other" },
    { text: "\x1b]52;payload\x07" }, { text: "sk-proj-key" }, { bytes: -1 }, { hints: 500 },
    { written: true }, { canAccept: true }, { prompt: "!command" }, { prompt: "bad\ninput" },
    { status: "exited", exitCode: 0, canSend: false, prompt: null, written: false, canAccept: true },
  ]) {
    invoke.mockResolvedValueOnce({ ...frame(), ...invalid });
    await act(async () => { fireEvent.click(control("read")); });
    expect(control("status")).toHaveTextContent("could not be verified");
    expect(query("tail")).toBeNull();
    expect(query("send")).toBeNull();
  }
  invoke.mockResolvedValueOnce({ ...frame(), expiresAtMs: 1 });
  await act(async () => { fireEvent.click(control("read")); });
  expect(query("send")).toBeNull();
  expect(query("tail")).toBeNull();
  expect(screen.getByText(/snapshot expired/)).toBeVisible();
});

it("rejects the old prompt after lock, detached ownership or terminal replacement", async () => {
  await read();
  fireEvent.click(control("send"));
  const oldDecision = await screen.findByTestId("confirm-dialog-confirm");
  act(() => vault.setState({ transitionPending: true }));
  expect(query("tail")).toBeNull();
  expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
  fireEvent.click(oldDecision);
  act(() => vault.setState({ transitionPending: false, securityEpoch: 2 }));
  expect(actions()).toHaveLength(1);
  await read();
  fireEvent.click(control("send"));
  const replaced = await screen.findByTestId("confirm-dialog-confirm");
  act(() => fleet.setState({ ptyPresets: [{ ...ptyPreset, peerRef: "f".repeat(64) }] }));
  expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
  fireEvent.click(replaced);
  expect(actions()).toHaveLength(2);
  act(() => fleet.setState({ windowLabel: "detached" }));
  expect(query("review")).toBeNull();
});

it("removes every terminal action on a mixed catalog and does not expose a partial launch list", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=pty-review&mismatchedProgram=1");
  await act(async () => { await fleet.getState().refresh(); });
  expect(fleet.getState().ptyPresets).toEqual([]);
  expect(query("review")).toBeNull();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  const select = await screen.findByTestId("fleet-new-run-agent");
  expect(select.querySelector('[value^="pty:"]')).toBeNull();
  expect(select).toHaveTextContent("Codex");
  expect(actions()).toHaveLength(0);
});

it.each(["locked", "transition", "requiresUnlock", "revoked", "epoch", "subscription"])(
  "rejects a stale PTY plan without selecting its result (%s)", async (reason) => {
    const first = fleet.getState().selectedTaskId;
    const run = { projectId: "sample", objective: "public", baseRef: "main", leadAgent: "pty:aider", ptyPeerRef: ptyPreset.peerRef };
    const late = ["revoked", "epoch", "subscription"].includes(reason);
    if (reason === "locked") vault.setState({ state: "locked" });
    if (reason === "transition") vault.setState({ transitionPending: true });
    if (reason === "requiresUnlock") vault.setState({ requiresUnlock: true });
    const attempt = vi.fn(async () => {
      if (reason === "revoked") fleet.setState({ ptyPresets: [] });
      if (reason === "epoch") vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 });
      if (reason === "subscription") fleet.setState({ subscriptionId: "next" });
      return { ok: true, result: { runId: "other", taskId: "wrong" } };
    });
    invoke.mockImplementationOnce(attempt);
    await act(async () => { expect(await fleet.getState().createRunWithTasks(run)).toBe(false); });
    expect(attempt).toHaveBeenCalledTimes(late ? 1 : 0);
    expect(fleet.getState().selectedTaskId).toBe(first);
  },
);

it("requires a distinct read-only plan, a current preset and explicit permission to launch", async () => {
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  input("project", "example");
  input("objective", "!command");
  input("scope", "edit");
  input("agent", "pty:aider");
  expect(screen.getByTestId("fleet-new-run-scope")).toHaveValue("read");
  expect(screen.getByTestId("fleet-new-run-scope")).toBeDisabled();
  expect(screen.queryByTestId("fleet-request-document-edit")).toBeNull();
  const submit = screen.getByTestId("fleet-new-run-submit");
  expect(submit).toBeDisabled();
  input("objective", requestedPrompt());
  expect(submit).toBeEnabled();
  const run = { projectId: "sample", objective: "public", baseRef: "main", leadAgent: "pty:aider", ptyPeerRef: ptyPreset.peerRef };
  for (const invalid of [{ allowWrite: true }, { ptyPeerRef: "b".repeat(64) }, { requestModel: true }, { requestDocxRead: true }]) {
    expect(await fleet.getState().createRunWithTasks({ ...run, ...invalid })).toBe(false);
  }
  fireEvent.click(submit);
  const permission = await screen.findByTestId("fleet-approve-pty");
  expect(permission).not.toBeChecked();
  const approve = screen.getByTestId("fleet-plan-approve");
  expect(approve).toBeDisabled();
  fireEvent.click(permission);
  expect(approve).toBeEnabled();
  act(() => fleet.setState({ ptyPresets: [] }));
  expect(approve).toBeDisabled();
  expect(screen.getByTestId("fleet-plan-cancel")).toBeEnabled();
  const planned = invoke.mock.calls.find(([, a]) => a?.request?.command === "run.plan");
  expect(planned?.[1].request.params).toMatchObject({
    leadAgent: "pty:aider", requestedScope: ["worktree:read", "pty.review"], ptyPeerRef: ptyPreset.peerRef,
  });
});

it("accepts only bounded prompt text and path-free distinct preset descriptors", () => {
  expect(validPrompt("检查示例")).toBe(true);
  for (const unsafe of ["", "a".repeat(1025), "中".repeat(342), "a\r\nb", "Bearer example", " trailing space ", "/help"]) {
    expect(validPrompt(unsafe)).toBe(false);
  }
  expect(readPtyPresets([ptyPreset])).toEqual([ptyPreset]);
  expect(readPtyPresets([ptyPreset, ptyPreset])).toEqual([]);
  expect(readPtyPresets([{ ...ptyPreset, executable: "/private" }])).toEqual([]);
});

async function inspect(reply: unknown) {
  invoke.mockResolvedValueOnce(reply);
  await act(async () => { fireEvent.click(control("read")); });
  await waitFor(() => expect(control("read")).toBeEnabled());
}

function exitFrame() {
  return { ...frame(), status: "exited", canSend: false, prompt: null, written: false, writtenCount: 0,
    exitCode: 0, canAccept: false, text: "Finished terminal output" };
}

function rejected() {
  expect(control("status")).toHaveTextContent("could not be verified");
  for (const name of ["tail", "prompt", "follow", "send", "accept", "fail"]) expect(query(name)).toBeNull();
}

it.each(["substitution", "expiry", "additional field", "invalid text"])(
  "rejects a first line with %s and recovers only from a new review", async (cause) => {
    const patch = cause === "substitution" ? { prompt: "Explain another public example" }
      : cause === "expiry" ? { expiresAtMs: Date.now() + 120000 }
        : cause === "additional field" ? { raw: "private" } : { text: "Output \ud800" };
    await inspect({ ...frame(), ...patch });
    rejected();
    await read();
    expect(control("prompt")).toHaveTextContent(requestedPrompt());
    expect(control("send")).toBeEnabled();
    expect(actions().some(([, args]) => args.request.answer)).toBe(false);
  });

it.each(["same card", "reopened", "refreshed"])("never revives the original input after an observed exit on a %s task", async (where) => {
  await inspect(exitFrame());
  expect(control("fail")).toBeEnabled();
  if (where === "reopened") {
    fireEvent.click(screen.getByTestId("fleet-task-item-T-145"));
    fireEvent.click(screen.getByTestId("fleet-task-item-T-141"));
  }
  if (where === "refreshed") await act(async () => { await fleet.getState().refresh(); });
  await inspect(frame());
  rejected();
  await inspect({ ...exitFrame(), review: "b".repeat(64) });
  expect(control("fail")).toBeEnabled();
  expect(control("accept")).toBeDisabled();
  expect(actions().some(([, args]) => args.request.answer)).toBe(false);
});

it.each(["exit code", "count", "bytes", "output"])("rejects a changed final %s even with a fresh ticket", async (field) => {
  await inspect(exitFrame());
  const patch = field === "exit code" ? { exitCode: 9 } : field === "bytes" ? { bytes: 124 }
    : field === "count" ? { written: true, writtenCount: 1, canAccept: true } : { text: "Modified terminal output" };
  await inspect({ ...exitFrame(), ...patch, review: "a".repeat(64) });
  rejected();
  expect(actions()).toHaveLength(2);
});

it("keeps a replacement dispatch independent of the previous supervisor exit", async () => {
  await inspect(exitFrame());
  act(() => fleet.setState((state) => ({ tasks: state.tasks.map((row) => row.id === request.taskId
    ? { ...row, activeDispatchId: "new-dispatch", attemptCount: row.attemptCount + 1 } : row) })));
  await inspect({ ...frame(), dispatchId: "new-dispatch" });
  expect(control("send")).toBeEnabled();
  expect(query("accept")).toBeNull();
});

it("keeps the confirmed input count when returning to the same dispatch", async () => {
  await read();
  fireEvent.click(control("send"));
  invoke.mockResolvedValueOnce({ ...base, status: "written", ordinal: 1, operationId: "10000000-0000-4000-8000-000000000000" });
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-confirm")); });
  expect(control("status")).toHaveTextContent("written once");
  fireEvent.click(screen.getByTestId("fleet-task-item-T-145"));
  fireEvent.click(screen.getByTestId("fleet-task-item-T-141"));
  await inspect(frame());
  rejected();
  await inspect({ ...exitFrame(), written: true, writtenCount: 1, canAccept: true });
  expect(control("accept")).toBeEnabled();
  expect(actions().filter(([, args]) => !!args.request.answer)).toHaveLength(1);
});

it("compares the final viewport and shell phase without retaining the old prompt or requiring its old ticket", async () => {
  act(() => fleet.setState({ ptyPresets: [{ ...ptyPreset, viewport: true }] }));
  const viewport = { rows: ["Complete", ...Array(31).fill("")], columns: 120, cursorRow: 1,
    cursorColumn: 9, cursorVisible: true, alternate: false };
  const snapshot = { ...exitFrame(), viewport, shellHint: { ordinal: 1, phase: "commandEnd" } };
  await inspect(snapshot);
  expect(control("screen")).toHaveTextContent("Complete");
  const { tasks } = fleet.getState();
  act(() => { fleet.setState({ tasks: [] }); fleet.setState({ tasks }); });
  for (const patch of [{ viewport: { ...viewport, alternate: true } },
    { shellHint: { ordinal: 1, phase: "outputStart" } }]) {
    await inspect({ ...snapshot, ...patch });
    rejected();
    expect(query("screen")).toBeNull();
  }
  await inspect({ ...snapshot, review: "d".repeat(64) });
  expect(control("screen")).toHaveTextContent("Complete");
  expect(control("fail")).toBeEnabled();
});

it("explains unavailable success separately from the exit code and preserves a manual failure report", async () => {
  await inspect(exitFrame());
  expect(control("status")).toHaveTextContent("No input was confirmed");
  expect(control("accept")).toHaveAccessibleDescription(/No input was confirmed/);
  expect(control("accept")).toBeDisabled();
  expect(control("fail")).toBeEnabled();
  act(() => setLocale("zh-CN"));
  expect(control("status")).toHaveTextContent("没有已确认写入的输入");
  act(() => setLocale("en"));
  fireEvent.click(control("fail"));
  expect(await screen.findByTestId("confirm-dialog-cancel")).toHaveFocus();
  invoke.mockResolvedValueOnce({ ...base, writtenCount: 0, status: "reportAccepted", outcome: "failed" });
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-confirm")); });
  expect(control("status")).toHaveTextContent("Waiting for settlement");
  expect(control("read")).toBeDisabled();
  expect(control("read")).toHaveAccessibleDescription(/Waiting for settlement/);
  expect(actions().at(-1)?.[1].request.answer.action).toBe("fail");
  fireEvent.click(screen.getByTestId("fleet-task-item-T-145"));
  fireEvent.click(screen.getByTestId("fleet-task-item-T-141"));
  expect(control("read")).toBeDisabled();
  expect(query("fail")).toBeNull();
  expect(JSON.stringify(fleet.getState())).not.toContain("Finished terminal output");
});

it("keeps a previously confirmed line distinct from an uncertain later input", async () => {
  act(() => fleet.setState({ ptyPresets: [{ ...ptyPreset, maxInputs: 3 }] }));
  await inspect({ ...exitFrame(), writtenCount: 1, maxInputs: 3 });
  expect(control("status")).toHaveTextContent("The last input could not be confirmed");
  expect(control("fail")).toBeEnabled();
  expect(control("accept")).toBeDisabled();
  expect(query("send")).toBeNull();
  expect(query("follow")).toBeNull();
});

it.each(["extra field", "old operation format"])("treats a write receipt with %s as uncertain", async (cause) => {
  await read();
  fireEvent.click(control("send"));
  const receipt = { ...base, status: "written", ordinal: 1, operationId: "10000000-0000-4000-8000-000000000000" };
  invoke.mockResolvedValueOnce(cause === "extra field" ? { ...receipt, text: "private" }
    : { ...receipt, operationId: "10000000-0000-1000-8000-000000000000" });
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-confirm")); });
  expect(control("status")).toHaveTextContent("Input delivery is uncertain");
  expect(query("send")).toBeNull();
  expect(actions()).toHaveLength(2);
});

it("keeps the result unverified if a mixed report receipt carries input information", async () => {
  await inspect(exitFrame());
  fireEvent.click(control("fail"));
  invoke.mockResolvedValueOnce({ ...base, writtenCount: 0, status: "reportAccepted", outcome: "failed", ordinal: 1 });
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-confirm")); });
  rejected();
  expect(control("read")).toBeEnabled();
  expect(actions()).toHaveLength(2);
});

it.each(["vault", "subscription"])("discards an exit if it loses the %s while comparing the final screen", async (cause) => {
  let finish!: (value: ArrayBuffer) => void;
  const digest = vi.spyOn(crypto.subtle, "digest").mockImplementationOnce(() =>
    new Promise((resolve) => { finish = resolve; }));
  try {
    invoke.mockResolvedValueOnce(exitFrame());
    await act(async () => { fireEvent.click(control("read")); });
    expect(digest).toHaveBeenCalledOnce();
    expect(query("tail")).toBeNull();
    if (cause === "subscription") {
      const { subscriptionId } = fleet.getState();
      act(() => { fleet.setState({ subscriptionId: null }); fleet.setState({ subscriptionId }); });
    } else {
      act(() => { vault.setState({ transitionPending: true }); vault.setState({ transitionPending: false }); });
    }
    await act(async () => { finish(new ArrayBuffer(32)); });
    expect(query("fail")).toBeNull();
    expect(query("tail")).toBeNull();
    await read();
    expect(control("send")).toBeEnabled();
  } finally {
    digest.mockRestore();
  }
});
