import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { projectBuild, projectTest, projectRecipes, startProject, validMembers } from "../../../lib/orchestration/workspaceProject";
import { build, inspectJob, jobCapabilities, readRecipes, test } from "../../../lib/orchestration/workspaceJob";
import { planScope } from "../../../lib/orchestration/runPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";
import { interruptWorkspaceOwner, type WorkspaceLoss } from "./workspaceOwnerLoss";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const node = (key: string) => screen.getByTestId("fleet-" + key);
const change = (key: string, value: string) => fireEvent.change(node(key), { target: { value } });
const binding = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const url = window.location.href;
const locale = getLocale();
const digest = "ffda88090a4d69fcbdc5b8f2bfd7a8bc52d0489410f18b6e832c3507180abff2";
const entry = "src/example.py";
const files = ["pkg/__init__.py", "pkg/math.py"];
const endpoint = "orchestration_workspace_job";
const calls = (verb: string) => invoke.mock.calls.filter(([cmd, args]) =>
  cmd === endpoint && args.request.command.type === verb);

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=workspace-job&projectInputs=1");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function prepare(task = "T-141") {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-" + task));
  await waitFor(() => expect(node("job-tools")).toBeEnabled());
  fireEvent.click(node("job-tools"));
  await screen.findByTestId("fleet-job-recipe");
  change("job-recipe", task === "T-141" ? "python-modules" : "python-suite");
  change("job-path", entry);
}

it("R416 checks the complete source list before submission and clears dependencies on an entry change", async () => {
  await prepare();
  expect(node("job-review")).toBeDisabled();
  for (const text of ["../library.py", "test.py\nTEST.py", "other.py\nother.py/nested.py", "/unrelated.py",
    "node_modules/main.py", "example.py", "source.py", "lib.js", "pkg//lib.py", "secrets.py", "a.py\n\nb.py"]) {
    change("project-members", text);
    expect(node("project-invalid")).toBeVisible();
    expect(node("job-review")).toBeDisabled();
  }
  change("project-members", files.join("\n"));
  expect(node("job-review")).toBeEnabled();
  expect(node("job-command")).toHaveTextContent("-m compileall -q -f -r 8 /review");
  change("job-path", "src/new.py");
  expect(node("project-members")).toHaveValue("");
  expect(node("job-review")).toBeDisabled();
  expect(calls("inspect")).toHaveLength(0);
});

it("R416 shows each mapped name and digest and preserves native IME keys and cancellation", async () => {
  await prepare();
  change("project-members", files.join("\n") + "\n");
  const input = node("project-members");
  fireEvent.keyDown(input, { key: "Enter" });
  fireEvent.keyDown(input, { key: "Enter", ctrlKey: true, isComposing: true });
  fireEvent.keyDown(input, { key: "Escape", keyCode: 229 });
  expect(input).toHaveValue(files.join("\n") + "\n");
  expect(calls("inspect")).toHaveLength(0);
  input.focus();
  fireEvent.keyDown(input, { key: "Enter", ctrlKey: true });
  const message = await screen.findByTestId("confirm-dialog-message");
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  for (const text of ["3 files · 342 bytes", "src/example.py → /review/source.py", "src/pkg/math.py → /review/pkg/math.py",
    "pkg/__init__.py", "d".repeat(64), "e".repeat(64), digest, "read all selected files", "30 seconds"]) {
    expect(message).toHaveTextContent(text);
  }
  expect(calls("inspect")[0][1]).toEqual({ request: { ...binding,
    command: { type: "inspect", recipe: "python-modules", relativePath: entry, projectFiles: files } } });
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  expect(await screen.findByTestId("fleet-job-notice")).toHaveTextContent("dismissed");
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("start")).toHaveLength(0);
  fireEvent.keyDown(input, { key: "Escape" });
  expect(input).toHaveValue("");
  expect(node("job-path")).toHaveValue(entry);
});

it("R416 confirms the exact project digest and stops after an unverified start", async () => {
  await prepare();
  change("project-members", files.join("\n"));
  fireEvent.click(node("job-review"));
  fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
  expect(await screen.findByTestId("fleet-job-notice")).toHaveTextContent("Could not verify");
  expect(calls("start")).toHaveLength(1);
  expect(calls("start")[0][1].request.command).toEqual({ type: "start", confirmed: true, projectDigest: digest, review: expect.any(String) });
  expect(screen.queryByTestId("fleet-project-members")).toBeNull();
  expect(node("job-tools")).toBeDisabled();
  fireEvent.click(node("job-refresh"));
  await waitFor(() => expect(node("job-tools")).toBeEnabled());
  expect(calls("start")).toHaveLength(1);
});

it("R416 closes a pending decision on Vault change, including a different test recipe", async () => {
  await prepare("T-142");
  act(() => setLocale("zh-CN"));
  expect(node("job")).toHaveTextContent("测试选定的项目文件");
  change("project-members", files.join("\n"));
  fireEvent.keyDown(node("project-members"), { key: "Enter", metaKey: true });
  const message = await screen.findByTestId("confirm-dialog-message");
  expect(message).toHaveTextContent("共 3 个文件");
  expect(message).toHaveTextContent("src/example.py → /review/test_case.py");
  act(() => vault.setState({ securityEpoch: 99, state: "locked" }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
  expect(screen.queryByTestId("fleet-project-members")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it("R416 keeps legacy grants out of multi-file checks and validates each project language", async () => {
  const request = { workspaceAction: projectBuild, leadAgent: "Codex", projectId: "example", baseRef: "main", objective: "check" } as const;
  const ctx = { capabilities: ["run.plan", build, test], ptyPresets: [], acpV2Peer: null, windowLabel: "main" };
  expect(planScope(request, ctx)).toBeNull();
  const caps = jobCapabilities(["run.plan"], "main", [projectBuild, projectTest]);
  const current = { ...ctx, capabilities: caps };
  expect(planScope(request, current)).toEqual(["worktree:read", projectBuild]);
  expect(planScope({ ...request, workspaceAction: projectTest }, current)).toEqual(["worktree:read", projectTest]);
  expect(planScope({ ...request, workspaceAction: build }, current)).toBeNull();
  expect(planScope({ ...request, allowWrite: true }, current)).toBeNull();
  const members = ["pkg/lib.py", "sub/mod.rs", "inc/a.h", "inc/a.hpp", "pkg/test.py", "m.mjs"];
  for (const [index, { recipe, input }] of projectRecipes.entries()) {
    expect(validMembers(recipe, input, [members[index]])).toBe(true);
    expect(validMembers(recipe, input, [input.slice(8)])).toBe(false);
    expect(validMembers(recipe, input, ["x.txt"])).toBe(false);
  }
  await expect(readRecipes(binding, build)).rejects.toThrow();
  const [recipe] = await readRecipes(binding, projectBuild);
  await expect(inspectJob(binding, recipe, entry)).rejects.toThrow();
  await expect(inspectJob(binding, recipe, entry, undefined, Array.from({ length: 16 }, (_, i) => i + ".py"))).rejects.toThrow();
  expect(calls("inspect")).toHaveLength(0);
});

it("R416 verifies order, totals, target metadata, manifest digest and the returned operation", async () => {
  const [recipe] = await readRecipes(binding, projectBuild);
  const inspect = () => inspectJob(binding, recipe, entry, undefined, files);
  const data = await inspect();
  const mutate: ((t: typeof data.target) => void)[] = [
    (t) => { t.project!.files.reverse(); }, (t) => { t.project!.bytes++; }, (t) => { t.project!.sha256 = "a".repeat(64); },
    (t) => { t.project!.files[0].relativePath = "other.py"; }, (t) => { t.project!.files[1].sha256 = "d".repeat(64); },
    (t) => { t.input = "/review/renamed.py"; }, (t) => { t.bytes = 0; }, (t) => { delete t.project; },
    (t) => { Object.assign(t.project!.files[0], { text: "not for IPC" }); },
  ];
  for (const change of mutate) {
    const reply = structuredClone({ ...data, ...binding, status: "review" });
    change(reply.target);
    invoke.mockResolvedValueOnce(reply);
    await expect(inspect()).rejects.toThrow();
  }
  const started = { ...binding, status: "started", expiresAtMs: Date.now() + 40000,
    review: data.review, operationId: crypto.randomUUID(), projectDigest: digest };
  invoke.mockResolvedValueOnce({ ...started, projectDigest: "e".repeat(64) });
  await expect(startProject(binding, data.review, digest)).rejects.toThrow();
  invoke.mockResolvedValueOnce(started);
  await expect(startProject(binding, data.review, digest)).resolves.toBe(started.operationId);
});


const projectInterruptions: ReadonlyArray<readonly [string, WorkspaceLoss]> = [
  ["T-141", "slot"], ["T-141", "selection"], ["T-141", "error"], ["T-142", "subscription"], ["T-142", "vault"], ["T-142", "settingsOpen"],
];
it.each(projectInterruptions)("never reuses reviewed project input and digest for %s after transient %s", async (task, reason) => {
  await prepare(task);
  change("project-members", files.join("\n"));
  fireEvent.click(node("job-review"));
  const confirm = await screen.findByTestId("confirm-dialog-confirm");
  await act(async () => { interruptWorkspaceOwner(reason, task, task === "T-141" ? projectBuild : projectTest); confirm.click(); });
  expect(calls("start")).toHaveLength(0);
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("dismiss")[0][1].request).toMatchObject({ taskId: task, dispatchId: `disp-${task.slice(2)}` });
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(screen.queryByTestId("fleet-project-members")).toBeNull();
  await waitFor(() => expect(node("job-tools")).toBeEnabled());
});
