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
