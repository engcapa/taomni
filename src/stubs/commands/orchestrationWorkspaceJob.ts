// Renderer-only history and review. This fixture never runs a command.
import { projectBuild, projectRecipes, projectTest } from "../../lib/orchestration/workspaceProject";

import { debugExample } from "./orchestrationDebug";
import { renameExample } from "./orchestrationHeaderRename";
import { discoverExample } from "./orchestrationHeaderDiscovery";
import { publicHeadersExample } from "./orchestrationHeaders";
import { publicHeaderExample } from "./orchestrationHeader";

export const jobFixtureRecipe = {
  action: "workspace.build", recipe: "python-bytecode", program: "/usr/bin/python3", input: "/review/source.py",
  args: ["-I", "-S", "-X", "pycache_prefix=/tmp/cache", "-m", "py_compile", "/review/source.py"],
} as const;

export const languageFixtureRecipe = {
  action: "lsp.rename", recipe: "cpp-rename-preview", program: "/usr/lib/llvm-18/bin/clangd", input: "/review/source.cpp",
  args: ["--background-index=0", "--enable-config=0", "--clang-tidy=0", "--pch-storage=memory",
    "--limit-results=0", "--offset-encoding=utf-16", "--compile-commands-dir=/review", "--log=error", "-j=1"],
} as const;

export function workspaceJobFixture(args: Record<string, unknown>, generation: string,
  lifecycle: { jobStopRequested?: boolean } = {}) {
  const request = args.request as { taskId: string; dispatchId: string; generation: string;
    command: { type: string; operationId?: string; review?: string; recipe?: string; relativePath?: string; query?: unknown; projectFiles?: string[] } };
  const { taskId, dispatchId, command } = request;
  const binding = { generation, taskId, dispatchId };
  const fixture = new URLSearchParams(window.location.search).get("fleetFixture");
  if (fixture === "debug-step") return debugExample(lifecycle, binding, command);
  const language = fixture === "language-job";
  if (language) {
    if (generation !== request.generation) throw new Error();
    if (command.type === "headerDiscovery") return discoverExample(lifecycle, binding, command);
    const renameResult = renameExample(lifecycle, binding, command);
    if (renameResult) return renameResult;
    const tree = publicHeadersExample(lifecycle, binding, command);
    if (tree) return tree;
    const header = publicHeaderExample(lifecycle, binding, command);
    if (header) return header;
  }
  const project = !language && new URLSearchParams(window.location.search).get("projectInputs");
  if ((!language && fixture !== "workspace-job") || generation !== request.generation) throw new Error();
  const definition = language && taskId === "T-143" && dispatchId === "disp-143";
  const recipe = project ? projectRecipes.find((r) => r.recipe === (taskId === "T-141" ? "python-modules" : "python-suite"))!
    : !language ? jobFixtureRecipe : definition
    ? { ...languageFixtureRecipe, action: "lsp.definition", recipe: "cpp-definition" }
    : taskId === "T-142" ? { ...languageFixtureRecipe, action: "lsp.references", recipe: "cpp-references" } : languageFixtureRecipe;
  const now = Date.now();
  const running = taskId === "T-142" && dispatchId === "disp-142";
  if (!running && !definition && (taskId !== "T-141" || dispatchId !== "disp-141")) throw new Error();
  const operationId = running ? "875ea09e-0f5f-420a-988b-e6d92649d248" : "76264eea-eed6-486d-a87a-2f348baa9620";
  if (command.type === "history") {
    const instance = project ? {
      action: running ? projectTest : projectBuild, recipe: recipe.recipe, state: "consumed", exitCode: running ? 1 : 0,
    } : language ? { action: recipe.action, recipe: recipe.recipe, state: "consumed", exitCode: 0 } : running ? { action: "workspace.test", recipe: "python-tests", exitCode: null,
      state: lifecycle.jobStopRequested ? "unconfirmed" : "reading" }
      : { action: "workspace.build", recipe: "python-bytecode", state: "consumed", exitCode: 1 };
    return { ...binding, status: "history", items: [{ operationId, dispatchId, ...instance,
      startedAtMs: now - 5000, updatedAtMs: now, expiresAtMs: now + 85000 }] };
  }
  if (running && !language && !project && command.type === "cancel" && command.operationId === operationId && !lifecycle.jobStopRequested) {
    lifecycle.jobStopRequested = true;
    return { ...binding, status: "cancelling", operationId };
  }
  if (running && !language && !project) throw new Error();
  const review = "260cfb3d-9100-4344-b5a7-286a37c00365";
  if (command.type === "list") return { ...binding, status: "recipes", recipes: [structuredClone(recipe)] };
  if (command.type === "inspect" && command.recipe === recipe.recipe && command.relativePath === (language ? "src/example.cpp" : "src/example.py")) {
    if (project) {
      if (JSON.stringify(command.projectFiles) !== JSON.stringify(["pkg/__init__.py", "pkg/math.py"])) throw new Error();
      const sha256 = project === "invalid" ? "0".repeat(64) : running ? "310c06d095da984eddf7cb3c0ea390739179382f2859afdec3c14b251a311e93" : "ffda88090a4d69fcbdc5b8f2bfd7a8bc52d0489410f18b6e832c3507180abff2";
      return { ...binding, status: "review", review, expiresAtMs: now + 60000,
        target: { ...structuredClone(recipe), relativePath: command.relativePath, head: "a".repeat(40), base: "b".repeat(40),
          bytes: 250, sha256: "c".repeat(64), timeoutMs: 30000, project: { sha256, bytes: 342, files: [
            { relativePath: "src/pkg/__init__.py", input: "/review/pkg/__init__.py", bytes: 8, sha256: "d".repeat(64) },
            { relativePath: "src/pkg/math.py", input: "/review/pkg/math.py", bytes: 84, sha256: "e".repeat(64) },
          ] } } };
    }
    return { ...binding, status: "review", review, expiresAtMs: now + 60000,
      target: { ...structuredClone(recipe), ...(language ? { query: command.query } : {}), relativePath: command.relativePath,
        head: "a".repeat(40), base: "b".repeat(40), sha256: "c".repeat(64), bytes: 250, timeoutMs: 30000 } };
  }
  if (command.type === "dismiss" && command.review === review) return { ...binding, status: "dismissed", review };
  throw new Error("orch.error.sessionReadUnavailable");
}
