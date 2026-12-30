import { fields, operationApi, time, uuid, type OperationBinding } from "./workerOperation";
import type { OrchestrationTask } from "./ipc";

import { isLanguage, languageActions, languageRecipes, sameQuery, validQuery, type LanguageAction, type LanguageQuery } from "./languageJob";

import {
  isProject, matchesProject, projectRecipes, projectRecipeNames, validMembers, type Project, type ProjectAction,
} from "./workspaceProject";

export const build = "workspace.build";
export const test = "workspace.test";
export type WorkspaceAction = typeof build | typeof test | ProjectAction | LanguageAction;
const isJob = (s: unknown): s is WorkspaceAction => s === build || s === test || isProject(s) || isLanguage(s);

export function jobAction(scope?: string[]) {
  return scope?.find(isJob);
}

export function jobCapabilities(previous: string[], windowLabel: string | undefined, raw: unknown) {
  const capabilities = previous.filter((s) => !isJob(s));
  if (windowLabel === "main" && Array.isArray(raw) && raw.length <= 4 + languageActions.length && new Set(raw).size === raw.length
    && raw.every(isJob)) capabilities.push(...raw);
  return capabilities;
}

export function canPlanJob(agent: string, capabilities: string[], action: WorkspaceAction) {
  return isJob(action) && capabilities.includes(action) && capabilities.includes("run.plan")
    && ["Codex", "Claude Code", "ACP · Gemini", "acp-v2"].includes(agent);
}

export function canApproveJob(task: OrchestrationTask, capabilities: string[], action: WorkspaceAction) {
  return !task.parentTaskId && canPlanJob(task.agentId, capabilities, action)
    && task.requestedScope?.length === 2 && task.requestedScope.includes(action)
    && task.requestedScope.includes("worktree:read");
}

export interface Recipe {
  recipe: string;
  action: WorkspaceAction;
  program: string;
  input: string;
  args: string[];
}

const recipes: Recipe[] = [
  ...languageRecipes,
  ...projectRecipes,
  { action: build, recipe: "python-bytecode", program: "/usr/bin/python3", input: "/review/source.py",
    args: ["-I", "-S", "-X", "pycache_prefix=/tmp/cache", "-m", "py_compile", "/review/source.py"] },
  { action: build, recipe: "c-object", program: "/usr/bin/gcc", input: "/review/source.c",
    args: ["-std=c17", "-c", "/review/source.c", "-o", "/tmp/out.o"] },
  { action: build, recipe: "cpp-object", program: "/usr/bin/g++", input: "/review/source.cpp",
    args: ["-std=c++17", "-c", "/review/source.cpp", "-o", "/tmp/out.o"] },
  { action: build, recipe: "rust-metadata", program: "/usr/bin/rustc", input: "/review/source.rs",
    args: ["--edition=2021", "--crate-type=lib", "--emit=metadata", "-o", "/tmp/out.rmeta", "/review/source.rs"] },
  { action: test, recipe: "python-tests", program: "/usr/bin/python3", input: "/review/test_case.py",
    args: ["-I", "-B", "-S", "-m", "unittest", "discover", "-s", "/review", "-p", "test_case.py"] },
  { action: test, recipe: "node-tests", program: "/usr/bin/node", input: "/review/case.test.mjs",
    args: ["--test", "--test-concurrency=1", "/review/case.test.mjs"] },
];

export const recipeNames: Record<string, string> = {
  ...projectRecipeNames,
  "cpp-definition": "orchestration.languageDefinition",
  "cpp-references": "orchestration.languageReferences",
  "cpp-rename-preview": "orchestration.languageRename",
  "python-bytecode": "orchestration.jobPython",
  "c-object": "orchestration.jobC",
  "cpp-object": "orchestration.jobCpp",
  "rust-metadata": "orchestration.jobRust",
  "python-tests": "orchestration.jobPythonTests",
  "node-tests": "orchestration.jobNodeTests",
};

export const jobStates = {
  reading: "orchestration.jobRunning",
  cancelling: "orchestration.jobCancelling",
  cancelled: "orchestration.jobCancelled",
  ready: "orchestration.jobReady",
  consumed: "orchestration.jobReleased",
  failed: "orchestration.jobFailed",
  unconfirmed: "orchestration.jobUnknown",
  interrupted: "orchestration.jobInterrupted",
  revoked: "orchestration.jobRevoked",
  expired: "orchestration.jobExpired",
} as const;

export interface JobRecord {
  view?: "publicHeader" | "publicHeaders" | "publicRename";
  operationId: string;
  dispatchId: string;
  action: WorkspaceAction;
  recipe: string;
  state: keyof typeof jobStates;
  startedAtMs: number;
  updatedAtMs: number;
  expiresAtMs: number;
  exitCode: number | null;
}

export interface Preview extends Recipe {
  project?: Project;
  query?: LanguageQuery;
  relativePath: string;
  head: string;
  base: string;
  sha256: string;
  bytes: number;
  timeoutMs: number;
}
export const matchesRecipe = (tool: Recipe, item: Recipe) => !!item && item.recipe === tool.recipe && item.action === tool.action
  && item.program === tool.program && item.input === tool.input && JSON.stringify(item.args) === JSON.stringify(tool.args);
const oid = (v: string) => typeof v === "string" && /^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(v);
const api = operationApi("orchestration_workspace_job");
export const decideJob = api.decide;
export const cancelJob = api.cancel;

export function validJobPath(path: string, recipe: Recipe) {
  const ext = recipe.input.slice(recipe.input.lastIndexOf("."));
  return path.length <= 512 && path.endsWith(ext) && path.split("/").length <= 16
    && path.split("/").every((s) => /^[a-zA-Z0-9][a-zA-Z0-9_.-]{0,119}$/.test(s) && !s.endsWith(".") && !s.includes("..")
      && !["target", "vendor", "node_modules", "secrets"].includes(s.toLowerCase()));
}

export async function readRecipes(binding: OperationBinding, action: WorkspaceAction) {
  const reply = await api.request<{ status: string; recipes: Recipe[] }>(binding, { type: "list" }, 2);
  if (reply.status !== "recipes" || !Array.isArray(reply.recipes) || !reply.recipes.length || reply.recipes.length > recipes.length
    || !reply.recipes.every((r) => fields(r, 5) && r.action === action && recipes.some((v) => matchesRecipe(v, r)))
    || new Set(reply.recipes.map((r) => r.recipe)).size !== reply.recipes.length) throw new Error();
  return reply.recipes;
}

export async function inspectJob(binding: OperationBinding, recipe: Recipe, relativePath: string, query?: LanguageQuery,
  projectFiles?: string[]) {
  if (isProject(recipe.action) ? !validMembers(recipe.recipe, relativePath, projectFiles) : projectFiles !== undefined) throw new Error();
  if (isLanguage(recipe.action) ? !validQuery(recipe.action, query) : query !== undefined) throw new Error();
  if (!recipes.some((v) => matchesRecipe(v, recipe)) || !validJobPath(relativePath, recipe)) throw new Error();
  const reply = await api.request<{ status: string; review: string; expiresAtMs: number; target: Preview }>(
    binding, { type: "inspect", recipe: recipe.recipe, relativePath, ...(query ? { query } : {}), ...(projectFiles ? { projectFiles } : {}) }, 4);
  const { target, review, expiresAtMs } = reply;
  if (reply.status !== "review" || !uuid(review) || !time(expiresAtMs) || expiresAtMs <= Date.now()
    || expiresAtMs > Date.now() + 60000 || !fields(target, query || projectFiles ? 12 : 11) || !matchesRecipe(recipe, target)
    || (query && (!isLanguage(recipe.action) || !sameQuery(recipe.action, query, target.query)))
    || target.relativePath !== relativePath || !oid(target.head) || !oid(target.base)
    || typeof target.sha256 !== "string" || !/^[0-9a-f]{64}$/.test(target.sha256)
    || !Number.isInteger(target.bytes) || target.bytes < 1 || target.bytes > (query ? 131072 : 524288)
    || target.timeoutMs !== 30000 || (query === undefined && target.query !== undefined)
    || (projectFiles ? !await matchesProject(target, projectFiles) : target.project !== undefined)
    || expiresAtMs <= Date.now()) throw new Error();
  return { target, review, expiresAtMs };
}

export function activeJob(row: JobRecord) {
  return row.state === "reading" || row.state === "ready" || row.state === "cancelling";
}

function validJob(r: JobRecord, action: WorkspaceAction) {
  if (!fields(r, r?.view === undefined ? 9 : 10)
    || (r.view !== undefined && (r.view === "publicRename" ? action !== "lsp.rename"
      : (r.view !== "publicHeader" && r.view !== "publicHeaders")
      || (action !== "lsp.definition" && action !== "lsp.references")))
    || !uuid(r.operationId) || r.action !== action || typeof r.dispatchId !== "string"
    || !/^[a-zA-Z0-9_-]{1,128}$/.test(r.dispatchId) || !recipes.some((v) => v.recipe === r.recipe && v.action === action)
    || typeof r.state !== "string" || !Object.hasOwn(jobStates, r.state)
    || !time(r.startedAtMs) || !time(r.updatedAtMs) || !time(r.expiresAtMs)
    || r.expiresAtMs <= r.startedAtMs || r.expiresAtMs - r.startedAtMs > 90000) return false;
  if (r.exitCode === null) return !["ready", "consumed"].includes(r.state);
  return ["ready", "consumed", "expired", "revoked"].includes(r.state)
    && (!isLanguage(action) || r.exitCode === 0) && Number.isInteger(r.exitCode) && r.exitCode >= 0 && r.exitCode <= 255;
}

export async function readJobHistory(binding: OperationBinding, action: WorkspaceAction) {
  const reply = await api.request<{ status: string; items: JobRecord[] }>(binding, { type: "history" }, 2);
  if (reply.status !== "history" || !Array.isArray(reply.items) || reply.items.length > 20
    || !reply.items.every((v) => validJob(v, action)) || new Set(reply.items.map((v) => v.operationId)).size !== reply.items.length
    || reply.items.filter((v) => v.dispatchId === binding.dispatchId && activeJob(v)).length > 1) throw new Error();
  return reply.items;
}
