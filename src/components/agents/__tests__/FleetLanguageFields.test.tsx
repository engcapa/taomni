import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { definition, languageQuery, languageRecipes, references, rename, type LanguageAction } from "../../../lib/orchestration/languageJob";
import { inspectJob, jobCapabilities, readJobHistory } from "../../../lib/orchestration/workspaceJob";
import { planScope } from "../../../lib/orchestration/runPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { workspaceJobFixture } from "../../../stubs/commands/orchestrationWorkspaceJob";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const id = (key: string) => screen.getByTestId("fleet-" + key);
const change = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const binding = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const original = window.location.href;
const locale = getLocale();
const path = "src/example.cpp";
const draft = { line: "3", column: "10", identifier: "total", replacement: "amount" };
const query = { identifier: "total", replacement: "amount", dryRun: true, position: { line: 2, character: 9 } };
const recipe = (action: LanguageAction) => languageRecipes.find((entry) => entry.action === action)!;
const calls = (type: string) => invoke.mock.calls.filter(([cmd, args]) =>
  cmd === "orchestration_workspace_job" && args.request.command.type === type);

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=language-job");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", original);
});

async function open() {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await waitFor(() => expect(id("job-tools")).toBeEnabled());
}

async function select(action: LanguageAction) {
  await waitFor(() => expect(id("job-tools")).toBeEnabled());
  fireEvent.click(id("job-tools"));
  await screen.findByTestId("fleet-job-recipe");
  change("job-recipe", recipe(action).recipe);
  expect(id("job-command")).toHaveTextContent("/usr/lib/llvm-18/bin/clangd");
  expect(id("job-command")).toHaveTextContent("--enable-config=0");
  change("job-path", path);
  expect(id("job-review")).toBeDisabled();
  change("language-line", draft.line);
  change("language-column", draft.column);
  change("language-identifier", draft.identifier);
}

it("requires explicit language scope, keeps positions one-based on screen and treats rename solely as a preview", async () => {
  await open();
  expect(id("job-history")).toHaveTextContent("The worker collected the result");
  await select(rename);
  change("language-replacement", "total");
  expect(id("job-review")).toBeDisabled();
  change("language-replacement", "amount");
  const input = id("language-replacement");
  fireEvent.compositionStart(input);
  fireEvent.keyDown(input, { key: "Enter" });
  fireEvent.keyDown(input, { key: "Escape" });
  fireEvent.compositionEnd(input);
  fireEvent.keyDown(input, { key: "Enter", keyCode: 229 });
  expect(input).toHaveValue("amount");
  expect(calls("inspect")).toHaveLength(0);
  id("job-review").focus();
  fireEvent.click(id("job-review"));
  const message = await screen.findByTestId("confirm-dialog-message");
  expect(message).toHaveTextContent("Line 3, column 10 (UTF-16) · total");
  expect(message).toHaveTextContent("Proposed name amount");
  expect(message).toHaveTextContent("No file will be changed");
  expect(calls("inspect")[0][1].request).toEqual({ ...binding, command: {
    type: "inspect", relativePath: path, recipe: "cpp-rename-preview", query,
  } });
  const cancel = screen.getByTestId("confirm-dialog-cancel");
  expect(cancel).toHaveFocus();
  await act(async () => { fireEvent.keyDown(cancel, { key: "Escape" }); });
  expect(id("job-notice")).toHaveTextContent("No command was started");
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("start")).toHaveLength(0);
  change("job-path", "src/changed.cpp");
  expect(id("language-identifier")).toHaveValue("");
  expect(id("job-review")).toBeDisabled();
  expect(JSON.stringify(fleet.getState())).not.toContain("src/example.cpp");
});

it("rejects invalid coordinates, non-identifiers, swapped dry runs and unapproved payloads", async () => {
  expect(languageQuery(rename, draft)).toEqual(query);
  for (const invalid of [
    { line: "" }, { line: "0" }, { column: "1e2" }, { column: "-1" }, { column: "8192" }, { line: "8193" },
    { identifier: "1abc" }, { identifier: "ghp_private" }, { replacement: "same name" },
    { replacement: draft.identifier }, { replacement: "abc\n" }, { replacement: "x".repeat(65) },
  ]) expect(languageQuery(rename, { ...draft, ...invalid })).toBeUndefined();
  const selected = recipe(rename);
  const command = { type: "inspect", recipe: selected.recipe, relativePath: path, query };
  const reply = workspaceJobFixture({ request: { ...binding, command } }, binding.generation);
  if (!("target" in reply)) throw new Error();
  for (const change of [
    { query: { ...query, dryRun: false } }, { query: { ...query, position: { line: 2, character: 8 } } },
    { query: { ...query, identifier: "changed" } }, { query: { ...query, replacement: "other" } },
    { query: { ...query, command: "extra" } }, { query: undefined }, { relativePath: "other.cpp" },
    { bytes: 131073 }, { args: [] }, { program: "/usr/bin/clangd" }, { body: "unexpected" },
  ]) {
    invoke.mockResolvedValueOnce({ ...reply, target: { ...reply.target, ...change } });
    await expect(inspectJob(binding, selected, path, query)).rejects.toThrow();
  }
  await expect(inspectJob(binding, selected, path)).rejects.toThrow();
  await expect(inspectJob(binding, recipe(references), path, query)).rejects.toThrow();
  const stored = workspaceJobFixture({ request: { ...binding, command: { type: "history" } } }, binding.generation);
  if (!("items" in stored)) throw new Error();
  invoke.mockResolvedValueOnce({ ...stored, items: [{ ...stored.items[0], exitCode: 1 }] });
  await expect(readJobHistory(binding, rename)).rejects.toThrow();
});

it("withdraws consent on a switch or lock and cannot turn a lookup into a rename", async () => {
  await open();
  fireEvent.click(id("task-item-T-142"));
  await select(references);
  expect(screen.queryByTestId("fleet-language-replacement")).toBeNull();
  change("language-line", "9999");
  fireEvent.blur(id("language-line"));
  expect(id("language-line")).toHaveValue(8192);
  expect(id("language-hint")).toHaveTextContent("Position adjusted");
  change("language-line", "3");
  fireEvent.keyDown(id("language-identifier"), { key: "Enter" });
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("Find C++ references");
  expect(calls("inspect")[0][1].request.command.query).toEqual({
    identifier: "total", dryRun: false, position: { line: 2, character: 9 },
  });
  act(() => fleet.getState().selectTask("T-143"));
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  await select(definition);
  act(() => setLocale("zh-CN"));
  fireEvent.click(id("job-review"));
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("查找 C++ 定义");
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(screen.queryByTestId("fleet-job")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it("keeps language actions exclusive through plan and personal approval", async () => {
  await open();
  const caps = jobCapabilities(["run.plan", "lsp.rename"], "main", [definition, references]);
  expect(caps).toEqual(["run.plan", definition, references]);
  expect(jobCapabilities(caps, "detached", [rename])).toEqual(["run.plan"]);
  const ctx = { capabilities: caps, windowLabel: "main", acpV2Peer: null, ptyPresets: [] };
  const plan = { leadAgent: "Codex", projectId: "project", objective: "Check", baseRef: "main", workspaceAction: recipe(definition).action };
  expect(planScope(plan, ctx)).toEqual(["worktree:read", definition]);
  for (const patch of [{ workspaceAction: recipe(rename).action }, { allowWrite: true }, { requestDirectory: true }, { requestModel: true }]) {
    expect(planScope({ ...plan, ...patch }, ctx)).toBeNull();
  }
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-objective", "Review one name");
  change("new-run-project", "example");
  change("new-run-scope", "read");
  change("request-job", rename);
  expect(id("new-run-scope")).toBeDisabled();
  expect(id("request-file-stat")).toBeDisabled();
  expect(id("plan-scope")).toHaveTextContent("lsp.rename");
  fireEvent.click(id("new-run-submit"));
  const approve = await screen.findByTestId("fleet-approve-job");
  expect(approve.parentElement).toHaveTextContent("No file will be changed");
  expect(id("plan-approve")).toBeDisabled();
  fireEvent.click(approve);
  expect(id("plan-approve")).toBeEnabled();
  act(() => vault.setState({ securityEpoch: 8 }));
  expect(id("plan-approve")).toBeDisabled();
});
