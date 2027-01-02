import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  build, inspectJob, jobCapabilities, readJobHistory, readRecipes, test, validJobPath,
} from "../../../lib/orchestration/workspaceJob";
import { planScope } from "../../../lib/orchestration/runPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";
import { interruptWorkspaceOwner, workspaceLosses } from "./workspaceOwnerLoss";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const id = (key: string) => screen.getByTestId("fleet-" + key);
const change = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const binding = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const url = window.location.href;
const locale = getLocale();

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=workspace-job");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open() {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await waitFor(() => expect(id("job-tools")).toBeEnabled());
}

const calls = (type: string) => invoke.mock.calls.filter(([cmd, args]) =>
  cmd === "orchestration_workspace_job" && args.request.command.type === type);

async function select() {
  fireEvent.click(id("job-tools"));
  await screen.findByTestId("fleet-job-recipe");
  change("job-recipe", "python-bytecode");
  change("job-path", "src/example.py");
}

it("requests one fixed command family and rechecks the main-window plan on ownership changes", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-objective", "Check the parser");
  change("new-run-project", "example");
  change("new-run-scope", "edit");
  expect(id("request-job")).toBeDisabled();
  change("new-run-scope", "read");
  change("request-job", build);
  expect(id("request-redis-version")).toBeDisabled();
  expect(id("new-run-scope")).toBeDisabled();
  expect(id("plan-scope")).toHaveTextContent(build);
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(id("new-run-submit")).toBeDisabled();
  change("request-job", test);
  fireEvent.click(id("new-run-submit"));
  await screen.findByTestId("fleet-approve-job");
  expect(id("plan-approve")).toBeDisabled();
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  for (const scope of [["worktree:read", build], ["worktree:read"], [test], ["worktree:read", test, "worktree:write"]]) {
    expect(await fleet.getState().approvePlan(run, "approve", "example", "main", scope)).toBe(false);
  }
  fireEvent.click(id("approve-job"));
  expect(id("plan-approve")).toBeEnabled();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(id("plan-approve")).toBeDisabled();
  fireEvent.click(id("approve-job"));
  fireEvent.click(id("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", test]));
  expect(calls("start")).toHaveLength(0);
});

it("shows the selected file, exact command and revision digests before dispatch and dismisses without running", async () => {
  await open();
  expect(id("job-history")).toHaveTextContent("Process exit code 1");
  await select();
  for (const path of ["../a.py", "a.py --help", "src/a.js", ".hidden/path.py", "secrets/key.py", "a".repeat(121) + ".py"]) {
    change("job-path", path);
    expect(id("job-review")).toBeDisabled();
    expect(id("job-path-error")).toBeVisible();
  }
  change("job-path", "src/example.py");
  expect(id("job-command")).not.toHaveTextContent("example.py");
  fireEvent.click(id("job-review"));
  const dialog = await screen.findByTestId("confirm-dialog-message");
  for (const part of ["T-141", "src/example.py", "250 bytes", "a".repeat(40), "b".repeat(40), "c".repeat(64),
    "/usr/bin/python3 -I -S -X pycache_prefix=/tmp/cache -m py_compile /review/source.py", "30 seconds"]) {
    expect(dialog).toHaveTextContent(part);
  }
  expect(calls("inspect")[0][1]).toEqual({ request: { ...binding,
    command: { type: "inspect", recipe: "python-bytecode", relativePath: "src/example.py" } } });
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  expect(await screen.findByTestId("fleet-job-notice")).toHaveTextContent("dismissed");
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("start")).toHaveLength(0);
  act(() => setLocale("zh-CN"));
  expect(id("job-history")).toHaveTextContent("进程退出码 1");
});

it("does not retry an ambiguous start or reuse a preview after a missing receipt", async () => {
  await open();
  await select();
  fireEvent.click(id("job-review"));
  fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
  expect(await screen.findByTestId("fleet-job-notice")).toHaveTextContent("Could not verify");
  expect(id("job-tools")).toBeDisabled();
  expect(screen.queryByTestId("fleet-job-path")).toBeNull();
  expect(calls("start")[0][1]).toEqual({ request: { ...binding,
    command: { type: "start", confirmed: true, review: expect.any(String) } } });
  fireEvent.click(id("job-refresh"));
  await waitFor(() => expect(id("job-tools")).toBeEnabled());
  expect(calls("start")).toHaveLength(1);
});

it.each(["epoch", "dispatch", "frozen", "capability", "window"])("aborts a pending job on %s change", async (which) => {
  await open();
  await select();
  fireEvent.click(id("job-review"));
  await screen.findByTestId("confirm-dialog-confirm");
  act(() => {
    if (which === "epoch") vault.setState({ state: "locked", securityEpoch: 9 });
    if (which === "window") fleet.setState({ windowLabel: "viewer" });
    if (which === "capability") fleet.setState({ capabilities: ["run.plan"] });
    if (which === "dispatch") fleet.setState({ tasks: fleet.getState().tasks.map((item) => ({ ...item, activeDispatchId: "other" })) });
    if (which === "frozen") fleet.setState({ runs: fleet.getState().runs.map((run) => ({ ...run, state: "frozen" })) });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  expect(calls("start")).toHaveLength(0);
  expect(screen.queryByTestId("fleet-job-path")).toBeNull();
});

it("binds stop to the current operation and preserves uncertainty across task switches", async () => {
  await open();
  fireEvent.click(id("task-item-T-142"));
  fireEvent.click(await screen.findByTestId("fleet-job-stop"));
  await waitFor(() => expect(id("job-history")).toHaveTextContent("Process exit unconfirmed"));
  expect(screen.queryByTestId("fleet-job-stop")).toBeNull();
  fireEvent.click(id("task-item-T-141"));
  await waitFor(() => expect(id("job-tools")).toBeEnabled());
  fireEvent.click(id("task-item-T-142"));
  await waitFor(() => expect(id("job-history")).toHaveTextContent("Process exit unconfirmed"));
  expect(calls("cancel")).toHaveLength(1);
  expect(calls("cancel")[0][1].request.dispatchId).toBe("disp-142");
});

it("rejects substituted recipes, expired previews, unknown fields and unverified exit statuses", async () => {
  const recipe = (await readRecipes(binding, build))[0];
  expect(validJobPath("/bad.py", recipe)).toBe(false);
  const path = "src/example.py";
  const preview = await inspectJob(binding, recipe, path);
  for (const patch of [{ relativePath: "src/other.py" }, { head: "main" }, { bytes: 524289 }, { sha256: "1" },
    { program: "/bin/sh" }, { args: [...recipe.args, "extra"] }, { action: test }, { timeoutMs: 30001 }, { source: "bad" }]) {
    const target = { ...preview.target, ...patch };
    invoke.mockResolvedValueOnce({ ...binding, status: "review", ...preview, target });
    await expect(inspectJob(binding, recipe, path)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...binding, status: "review", ...preview, expiresAtMs: Date.now() - 1 });
  await expect(inspectJob(binding, recipe, path)).rejects.toThrow();
  const item = (await readJobHistory(binding, build))[0];
  for (const patch of [{ exitCode: 256 }, { exitCode: null }, { state: "unconfirmed" }, { recipe: "node-tests" }, { stdout: "bad" }]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "history", items: [{ ...item, ...patch }] });
    await expect(readJobHistory(binding, build)).rejects.toThrow();
  }
  for (const recipes of [[{ ...recipe, program: "sh" }], [recipe, recipe], [{ ...recipe, args: [] }]]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "recipes", recipes });
    await expect(readRecipes(binding, build)).rejects.toThrow();
  }
  expect(calls("start")).toHaveLength(0);
});

it("requires a verified provider, exclusive action and a main-window capability", () => {
  const capabilities = jobCapabilities(["run.plan", test], "main", [build]);
  expect(capabilities).toEqual(["run.plan", build]);
  for (const invalid of [[build, build], ["shell"], true, undefined]) {
    expect(jobCapabilities(capabilities, "main", invalid)).toEqual(["run.plan"]);
  }
  expect(jobCapabilities(capabilities, "viewer", [build])).toEqual(["run.plan"]);
  const ctx = { capabilities, ptyPresets: [], acpV2Peer: null, windowLabel: "main" };
  const input = { workspaceAction: build, leadAgent: "Codex", projectId: "p", baseRef: "main", objective: "check" } as const;
  expect(planScope(input, ctx)).toEqual(["worktree:read", build]);
  for (const patch of [{ requestPostgres: true }, { requestMysql: true }, { allowWrite: true }, { requestDocxRead: true },
    { requestModel: true }, { redisProjection: "boolean" as const }, { workspaceAction: test as typeof test }, { leadAgent: "Taomni Built-in" }]) {
    expect(planScope({ ...input, ...patch }, ctx)).toBeNull();
  }
});


it.each(workspaceLosses)("revokes a reviewed ordinary build after transient %s even before render", async (reason) => {
  await open();
  await select();
  fireEvent.click(id("job-review"));
  const confirm = await screen.findByTestId("confirm-dialog-confirm");
  await act(async () => { interruptWorkspaceOwner(reason, "T-141", build); confirm.click(); });
  expect(calls("start")).toHaveLength(0);
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("dismiss")[0][1].request).toMatchObject(binding);
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(screen.queryByTestId("fleet-job-path")).toBeNull();
  await waitFor(() => expect(id("job-tools")).toBeEnabled());
  await select();
  fireEvent.click(id("job-review"));
  expect(await screen.findByTestId("confirm-dialog-confirm")).toBeEnabled();
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(calls("dismiss")).toHaveLength(2));
  expect(calls("start")).toHaveLength(0);
});

it("retires an original ordinary inspect result arriving after transient owner loss", async () => {
  await open();
  await select();
  let finish!: (reply: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  await act(async () => { fireEvent.click(id("job-review")); });
  const [name, args] = calls("inspect")[0];
  const reply = await invokeOrchestration<{ review: string }>(name, args);
  await act(async () => { interruptWorkspaceOwner("subscription", "T-141", build); finish(reply); });
  expect(calls("start")).toHaveLength(0);
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("dismiss")[0][1].request).toEqual({ ...binding, command: { type: "dismiss", review: reply.review } });
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(screen.queryByTestId("fleet-job-path")).toBeNull();
});

it("does not start a single-file test from old consent; the synthetic test worker has its own ordinary recipe", async () => {
  const task = { generation: binding.generation, taskId: "T-142", dispatchId: "disp-142" };
  const recipe = { action: test, recipe: "python-tests", program: "/usr/bin/python3", input: "/review/test_case.py",
    args: ["-I", "-B", "-S", "-m", "unittest", "discover", "-s", "/review", "-p", "test_case.py"] };
  const review = "260cfb3d-9100-4344-b5a7-286a37c00365";
  invoke.mockImplementation(async (cmd, args) => {
    const request = args?.request;
    if (cmd !== "orchestration_workspace_job" || request?.taskId !== task.taskId) return invokeOrchestration(cmd, args);
    const decision = request.command;
    if (decision.type === "history") return { ...task, status: "history", items: [] };
    if (decision.type === "list") return { ...task, status: "recipes", recipes: [recipe] };
    if (decision.type === "inspect") return { ...task, status: "review", review, expiresAtMs: Date.now() + 60000,
      target: { ...recipe, relativePath: "src/example.py", head: "a".repeat(40), base: "b".repeat(40), bytes: 250, sha256: "c".repeat(64), timeoutMs: 30000 } };
    if (decision.type === "dismiss") return { ...task, status: "dismissed", review };
    throw new Error("No synthetic command execution");
  });
  await open();
  fireEvent.click(id("task-item-T-142"));
  await waitFor(() => expect(id("job-tools")).toBeEnabled());
  fireEvent.click(id("job-tools"));
  await screen.findByTestId("fleet-job-recipe");
  change("job-recipe", "python-tests");
  change("job-path", "src/example.py");
  fireEvent.click(id("job-review"));
  const confirm = await screen.findByTestId("confirm-dialog-confirm");
  await act(async () => { interruptWorkspaceOwner("subscription", "T-142", test); confirm.click(); });
  expect(calls("start")).toHaveLength(0);
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("dismiss")[0][1].request).toEqual({ ...task, command: { type: "dismiss", review } });
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(screen.queryByTestId("fleet-job-path")).toBeNull();
});

it("preserves empty-Vault ordinary workspace use but never reuses consent after an observed Vault state transition", async () => {
  await open();
  expect(vault.getState().state).toBe("empty");
  await select();
  fireEvent.click(id("job-review"));
  const confirm = await screen.findByTestId("confirm-dialog-confirm");
  await act(async () => {
    vault.setState({ state: "unlocked" });
    vault.setState({ state: "empty" });
    confirm.click();
  });
  expect(calls("start")).toHaveLength(0);
  expect(calls("dismiss")).toHaveLength(1);
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  await waitFor(() => expect(id("job-tools")).toBeEnabled());
});

it("reads and stops an original running workspace test even when it no longer holds a new execution slot", async () => {
  await open();
  fireEvent.click(id("task-item-T-142"));
  await screen.findByTestId("fleet-job-stop");
  const count = calls("history").length;
  act(() => fleet.setState((s) => ({ tasks: s.tasks.map((row) => row.id === "T-142" ? { ...row, slotHeld: false } : row) })));
  const stop = await screen.findByTestId("fleet-job-stop");
  expect(calls("history").length).toBeGreaterThan(count);
  expect(screen.queryByTestId("fleet-job-tools")).toBeNull();
  expect(stop).toBeEnabled();
  fireEvent.click(stop);
  await waitFor(() => expect(id("job-history")).toHaveTextContent("Process exit unconfirmed"));
  expect(calls("cancel")).toHaveLength(1);
  expect(calls("cancel")[0][1].request).toMatchObject({ taskId: "T-142", dispatchId: "disp-142" });
  expect(calls("start")).toHaveLength(0);
  expect(screen.queryByTestId("fleet-job-tools")).toBeNull();
});

it("uses only fresh independent history when an already submitted ordinary workspace acknowledgement returns late", async () => {
  await open();
  await select();
  fireEvent.click(id("job-review"));
  const confirm = await screen.findByTestId("confirm-dialog-confirm");
  const operationId = "a1c7dc2f-4bd3-4c4d-9ed0-96932b367c13";
  let started = 0;
  let cancelled = false;
  let finish!: () => void;
  invoke.mockImplementation(async (cmd, args) => {
    const request = args?.request;
    if (cmd !== "orchestration_workspace_job" || request?.taskId !== binding.taskId) return invokeOrchestration(cmd, args);
    const decision = request.command;
    if (decision.type === "start") {
      started = Date.now();
      await new Promise<void>((resolve) => { finish = resolve; });
      return { ...binding, status: "started", review: decision.review, operationId, expiresAtMs: started + 90000 };
    }
    if (decision.type === "history" && started) return { ...binding, status: "history", items: [{
      operationId, dispatchId: binding.dispatchId, action: build, recipe: "python-bytecode", state: cancelled ? "revoked" : "ready",
      startedAtMs: started, updatedAtMs: Date.now(), expiresAtMs: started + 90000, exitCode: 0,
    }] };
    if (decision.type === "cancel" && decision.operationId === operationId) {
      cancelled = true;
      return { ...binding, status: "revoked", operationId };
    }
    return invokeOrchestration(cmd, args);
  });
  await act(async () => { confirm.click(); });
  await waitFor(() => expect(finish).toBeTypeOf("function"));
  const previousHistory = calls("history").length;
  await act(async () => { interruptWorkspaceOwner("subscription", "T-141", build); });
  await screen.findByText(/Exit code available to this worker once/);
  expect(calls("history").length).toBeGreaterThan(previousHistory);
  const independent = calls("history").length;
  await act(async () => { finish(); });
  expect(calls("history")).toHaveLength(independent);
  expect(calls("start")).toHaveLength(1);
  expect(calls("cancel")).toHaveLength(0);
  expect(screen.queryByTestId("fleet-job-path")).toBeNull();
  fireEvent.click(id("job-stop"));
  await screen.findByText(/Permission withdrawn/);
  expect(calls("cancel")).toHaveLength(1);
  expect(calls("cancel")[0][1].request).toEqual({ ...binding, command: { type: "cancel", operationId } });
});
