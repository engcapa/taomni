import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  generateInput, inputAcknowledged, inputDecision, inputGrant, inputTarget, inspectScript, listInputs,
  type InputReview, type ScriptReview,
} from "../../../lib/orchestration/worktreeInput";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = location.href;
const locale = getLocale();
const id = (v: string) => "fleet-" + v;
const item = (v: string) => screen.getByTestId(id(v));
const find = (v: string) => screen.findByTestId(id(v));
const absent = (v: string) => expect(screen.queryByTestId(id(v))).toBeNull();
const click = (v: string) => fireEvent.click(item(v));
const dialog = (id: string) => screen.getByTestId("confirm-dialog-" + id);
const approve = () => item("plan-approve");
const ask = "orchestration_workspace_job";
const get = () => inputTarget(fleet.getState(), vault.getState(), "T-141")!;
const steps = () => invoke.mock.calls.flatMap(([cmd, args]) => cmd === ask && args.request.input ? [args.request.input] : []);
const executions = () => steps().filter((s) => s.type === "runSetup");
const decisions = () => invoke.mock.calls.filter(([cmd, args]) =>
  cmd === "orchestration_request" && args.request.command === "run.approve");

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  vi.stubGlobal("crypto", webcrypto);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  setLocale(locale);
  history.replaceState({}, "", url);
});

async function open(flags = "&generator=1") {
  history.replaceState({}, "", "/?fleetFixture=worktree-input" + flags);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await find("task-item-T-141"));
  await find("input-list");
}

async function review(index = 0) {
  click("setup-list");
  fireEvent.change(await find("input-choice"), { target: { value: String(index) } });
  click("input-read-consent");
  click("input-read");
  await find("setup-script");
}

async function prepare() {
  await review();
  click("setup-offline");
  click("setup-execute");
  item("setup-generate").focus();
  click("setup-generate");
  await screen.findByTestId("confirm-dialog-confirm");
}

async function example(script: ScriptReview) {
  const text = "Reviewed public output\n";
  const bytes = new TextEncoder().encode(text);
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
  const sha256 = Array.from(digest, (v) => v.toString(16).padStart(2, "0")).join("");
  const { index, catalog, environment } = script;
  const { generation, taskId, runId, subscriptionId, revision } = script.target;
  return { generation, taskId, runId, subscriptionId, revision,
    result: { status: "review", text, bytes: bytes.length, sha256, index, catalog, review: crypto.randomUUID(),
      expiresAtMs: Date.now() + 110000, generated: { scriptSha256: script.sha256, environment, exit: 0,
        operation: "f".repeat(64) } } };
}

it("keeps the script capability independent from sharing an existing public sample", async () => {
  await open("");
  absent("setup-list");
  expect(approve()).toBeEnabled();
  await expect(listInputs(get(), true)).rejects.toThrow();
  expect(steps()).toEqual([]);
});

it.each([0, 1])("shows the exact pinned command and all code for generator %i without authorizing it", async (index) => {
  await open();
  expect(steps()).toEqual([]);
  await review(index);
  expect(item("setup-details")).toHaveTextContent(index ? "node --no-addons report.mjs" : "python3 -I -B -S sample.py");
  expect(item("setup-details")).toHaveTextContent("linux-offline-v1");
  expect(item("setup-script")).toHaveFocus();
  expect(item("setup-script").textContent).toBe(index ? "console.log('Public report');\n" : "print('Generated public example')\n");
  expect(item("plan-grant")).toBeDisabled();
  expect(approve()).toBeDisabled();
  absent("input-public");
  expect(item("setup-generate")).toBeDisabled();
  click("setup-execute");
  expect(item("setup-generate")).toBeDisabled();
  click("setup-offline");
  expect(item("setup-generate")).toBeEnabled();
  expect(approve()).toBeDisabled();
  click("input-clear");
  expect(item("setup-list")).toHaveFocus();
  expect(steps().map((v) => v.type)).toEqual(["listSetup", "readSetup", "dismiss"]);
  expect(approve()).toBeEnabled();
  expect(JSON.stringify(fleet.getState())).not.toContain("sample.py");
});

it("uses a local confirmation and never substitutes a normal plan if sandbox execution is unavailable", async () => {
  await open();
  await prepare();
  expect(dialog("message")).toHaveTextContent("T-141");
  expect(dialog("message")).toHaveTextContent("generated.sample");
  expect(dialog("message")).toHaveTextContent("python3 -I -B -S sample.py");
  expect(dialog("message")).toHaveTextContent("15 seconds");
  await act(async () => { fireEvent.click(dialog("cancel")); });
  await waitFor(() => expect(item("setup-generate")).toHaveFocus());
  expect(executions()).toEqual([]);
  click("setup-generate");
  fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
  expect(await find("setup-error")).toHaveTextContent("Check bubblewrap");
  expect(executions()).toEqual([{ type: "runSetup", review: expect.any(String), index: 0, manifest: "d".repeat(64),
    sha256: expect.stringMatching(/^[a-f0-9]{64}$/), confirmed: true, offline: true }]);
  expect(approve()).toBeDisabled();
  absent("setup-script");
  absent("input-text");
  expect(decisions()).toHaveLength(0);
  click("input-clear");
  expect(approve()).toBeEnabled();
  expect(item("setup-list")).toHaveFocus();
});

it.each(["task", "capability", "epoch", "edit"])("withdraws an open execution proposal after %s changes", async (why) => {
  await open();
  await prepare();
  if (why === "task") act(() => fleet.setState({ selectedTaskId: "T-142" }));
  if (why === "capability") act(() => fleet.setState({ capabilities: ["run.plan", "worktree.input"] }));
  if (why === "epoch") act(() => vault.setState({ securityEpoch: 21 }));
  if (why === "edit") click("setup-offline");
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  expect(executions()).toHaveLength(0);
  expect(decisions()).toHaveLength(0);
  if (why === "edit") expect(item("setup-generate")).toBeDisabled();
  else {
    absent("setup-script");
    expect(steps().at(-1).type).toBe("dismiss");
  }
});

it("requires a distinct decision on the proposed output, then submits only the confirmed evidence", async () => {
  await open();
  const target = get();
  const script = await inspectScript(target, await listInputs(target, true), 0);
  const output = await example(script);
  await prepare();
  invoke.mockResolvedValueOnce(output);
  fireEvent.click(dialog("confirm"));
  expect(await find("input-text")).toHaveTextContent("Reviewed public output");
  expect(item("setup-result")).toHaveTextContent("before sharing");
  absent("setup-script");
  absent("setup-offline");
  expect(item("input-public")).not.toBeChecked();
  expect(item("input-confirm")).not.toBeChecked();
  expect(approve()).toBeDisabled();
  click("input-confirm");
  expect(approve()).toBeDisabled();
  click("input-public");
  expect(approve()).toBeEnabled();
  expect(decisions()).toHaveLength(0);
  fireEvent.click(approve());
  expect(await find("input-error")).toHaveTextContent("could not be confirmed");
  expect(decisions()).toHaveLength(1);
  const params = decisions()[0][1].request.params;
  expect(params.worktreeInput).toEqual({ manifest: script.catalog.manifest, index: 0, taskId: target.taskId,
    review: output.result.review, sha256: output.result.sha256, generated: output.result.generated,
    public: true, confirmed: true });
  expect(params.approvedScope).toEqual(["worktree:read"]);
  expect(JSON.stringify(params)).not.toContain("sample.py");
  expect(JSON.stringify(params)).not.toContain("Reviewed public output");
  expect(approve()).toBeDisabled();
  expect(executions()).toHaveLength(1);
});

it("cancels a delayed generation and dismisses a second ticket that arrives afterwards", async () => {
  await open();
  const t = get();
  const script = await inspectScript(t, await listInputs(t, true), 0);
  const output = await example(script);
  await prepare();
  let finish!: () => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = () => resolve(output); }));
  fireEvent.click(dialog("confirm"));
  expect(await find("input-pending")).toHaveTextContent("isolated process");
  expect(approve()).toBeDisabled();
  expect(item("input-clear")).toHaveTextContent("Request cancellation");
  click("input-clear");
  expect(item("setup-error")).toHaveTextContent("could not be confirmed");
  expect(steps().at(-1)).toEqual({ type: "dismiss", review: executions()[0].review });
  await act(async () => { finish(); });
  await waitFor(() => expect(steps().at(-1)).toEqual({ type: "dismiss", review: output.result.review }));
  absent("input-text");
  absent("input-public");
  expect(approve()).toBeDisabled();
  expect(decisions()).toHaveLength(0);
});

it("recovers from a lost catalog reply without exposing a late result", async () => {
  await open();
  const owner = get();
  const catalog = await listInputs(owner, true);
  const { generation, taskId, runId, revision, subscriptionId } = owner;
  const response = { generation, taskId, runId, revision, subscriptionId, result: { status: "setupList", catalog } };
  let finish!: () => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = () => resolve(response); }));
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  click("setup-list");
  expect(approve()).toBeDisabled();
  act(() => { vi.advanceTimersByTime(15001); });
  expect(item("input-error")).toHaveTextContent("timed out");
  click("input-clear");
  vi.useRealTimers();
  await act(async () => { finish(); });
  absent("input-choice");
  expect(approve()).toBeEnabled();
  expect(item("setup-list")).toHaveFocus();
  expect(executions()).toHaveLength(0);
});

it("withdraws a timed-out execution and does not reuse its late receipt on the next selection", async () => {
  await open();
  const owner = get();
  const script = await inspectScript(owner, await listInputs(owner, true), 0);
  const output = await example(script);
  await prepare();
  let finish!: () => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = () => resolve(output); }));
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  await act(async () => { fireEvent.click(dialog("confirm")); });
  expect(item("input-pending")).toHaveTextContent("isolated process");
  act(() => { vi.advanceTimersByTime(35001); });
  expect(item("setup-error")).toHaveTextContent("could not be confirmed");
  expect(approve()).toBeDisabled();
  expect(steps().at(-1)).toEqual({ type: "dismiss", review: executions()[0].review });
  vi.useRealTimers();
  click("input-clear");
  await review(1);
  await act(async () => { finish(); });
  await waitFor(() => expect(steps().at(-1)).toEqual({ type: "dismiss", review: output.result.review }));
  expect(item("setup-script")).toHaveTextContent("Public report");
  expect(item("setup-generate")).toBeDisabled();
  absent("input-text");
  expect(executions()).toHaveLength(1);
  expect(decisions()).toHaveLength(0);
});

it("binds the script, exact program, output name and isolation before enabling execution", async () => {
  await open();
  const t = get();
  const catalog = await listInputs(t, true);
  const script = await inspectScript(t, catalog, 0);
  const { target: _owner, ...result } = script;
  const { generation, taskId, runId, revision, subscriptionId } = t;
  const envelope = { generation, taskId, runId, revision, subscriptionId };
  for (const change of [
    { relativeCwd: "../unrelated" }, { program: "/usr/bin/python3" }, { program: "shell" },
    { args: ["-B", "-I", "-S", "sample.py"] }, { args: ["-I", "-B", "-S", "../sample.py"] },
    { reviewedOutput: { ...result.step.reviewedOutput, file: "other.sample" } },
    { reviewedOutput: { ...result.step.reviewedOutput, isolation: "native" } }, { files: ["unexpected"] },
  ]) {
    invoke.mockResolvedValueOnce({ ...envelope, result: { ...result, step: { ...result.step, ...change } } });
    await expect(inspectScript(t, catalog, 0)).rejects.toThrow();
    expect(steps().at(-1)).toEqual({ type: "dismiss", review: script.review });
  }
  expect(executions()).toHaveLength(0);
  await expect(generateInput(t, script, false, true)).rejects.toThrow();
  await expect(generateInput(t, script, true, false)).rejects.toThrow();
  for (const change of [{ environment: "bad" }, { expiresAtMs: NaN }, { index: 17 }, { status: "review" }]) {
    await expect(generateInput(t, { ...script, ...change } as ScriptReview, true, true)).rejects.toThrow();
  }
  await expect(generateInput({ ...t, epoch: t.epoch + 1 }, script, true, true)).rejects.toThrow();
  expect(executions()).toEqual([]);
});

it("rejects output substitution, repeated tickets and incomplete exit receipts", async () => {
  await open();
  const owner = get();
  const script = await inspectScript(owner, await listInputs(owner, true), 0);
  const reply = await example(script);
  const result = reply.result;
  for (const change of [
    { generated: undefined }, { generated: null }, { review: script.review }, { text: "Changed output" },
    ...[{ operation: "bad" }, { exit: 2 }, { environment: "9".repeat(64) }, { scriptSha256: "9".repeat(64) },
      { stderr: "unknown" }].map((v) => ({ generated: { ...result.generated, ...v } })),
  ]) {
    invoke.mockResolvedValueOnce({ ...reply, result: { ...result, ...change } });
    await expect(generateInput(owner, script, true, true)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(reply);
  const review = await generateInput(owner, script, true, true) as InputReview;
  const approval = inputDecision(review, true, true)!;
  expect(inputGrant(approval, owner)).toEqual(approval.grant);
  expect(inputGrant(approval, { ...owner, setup: undefined })).toBeUndefined();
  const input = { taskId: owner.taskId, status: "approved", copied: false, sha256: result.sha256,
    index: result.index, manifest: result.catalog.manifest };
  const ack = { runId: owner.runId, decision: "approve", affectedTasks: 3, worktreeInput: input };
  expect(inputAcknowledged(approval, ack)).toBe(false);
  for (const exit of [0, 1]) {
    expect(inputAcknowledged(approval, { ...ack,
      worktreeInput: { ...input, generated: { ...result.generated, exit } } })).toBe(exit === 0);
  }
  expect(decisions()).toHaveLength(0);
});
