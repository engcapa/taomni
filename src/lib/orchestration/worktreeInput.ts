import { invoke } from "@tauri-apps/api/core";
import type { OrchestrationRun, OrchestrationTask } from "./ipc";
import { fields, time, uuid } from "./workerOperation";

export interface InputTarget {
  generation: string;
  subscriptionId: string;
  runId: string;
  taskId: string;
  revision: string;
  projectId: string;
  baseRef: string;
  agentId: string;
  epoch: number;
}

export interface InputCatalog {
  projectId: string;
  baseRef: string;
  agentId: string;
  commit: string;
  manifest: string;
  files: string[];
  limitBytes: 8192;
}

interface Read {
  status: "review";
  catalog: InputCatalog;
  index: number;
  review: string;
  expiresAtMs: number;
  sha256: string;
  bytes: number;
  text: string;
}

export interface InputReview extends Read {
  target: InputTarget;
}

export interface InputDecision {
  target: InputTarget;
  expiresAtMs: number;
  grant: {
    manifest: string;
    taskId: string;
    index: number;
    review: string;
    sha256: string;
    confirmed: true;
    public: true;
  };
}

interface PlanState {
  windowLabel?: string | null;
  selectedTaskId: string | null;
  connected: boolean;
  loading: boolean;
  subscriptionId?: string | null;
  generation?: string | null;
  capabilities: string[];
  tasks: OrchestrationTask[];
  runs: OrchestrationRun[];
  error?: string | null;
}

interface VaultState {
  state: string;
  requiresUnlock: boolean;
  transitionPending: boolean;
  securityEpoch: number;
}

const hidden = /[\u0000-\u001f\u007f-\u009f\u061c\u00ad\u200b-\u200f\u2028-\u202e\u2060-\u206f\ufeff]/;
const sha = (raw: unknown) => typeof raw === "string" && /^[0-9a-f]{64}$/.test(raw) && !/^0+$/.test(raw);

export function inputTarget(s: PlanState, v: VaultState, taskId: string): InputTarget | undefined {
  if (s.windowLabel !== "main" || s.selectedTaskId !== taskId || !s.connected || s.loading || !s.generation || !s.subscriptionId
    || v.state !== "unlocked" || v.requiresUnlock || v.transitionPending || !s.capabilities.includes("worktree.input")
    || s.error === "orch.error.inputReceiptMissing") return;
  const task = s.tasks.find((row) => row.id === taskId);
  const run = s.runs.find((row) => row.id === task?.runId);
  if (!task?.planOnly || !run || run.state !== "active" || !run.projectId.startsWith("/")
    || !["Codex", "Claude Code"].includes(task.agentId) || run.leadAgent !== task.agentId || !run.baseRef
    || task.branch !== "task/" + run.id + "/analyze" || task.state !== "ready" || task.parentTaskId
    || task.activeDispatchId || task.attemptCount || !/^[1-9]\d*$/.test(task.revision)
    || hidden.test(run.projectId + run.baseRef)) return;
  const planned = s.tasks.filter((row) => row.runId === run.id);
  if (planned.length !== 3 || planned.some((row) => !row.planOnly || row.parentTaskId || !!row.attemptCount
    || row.activeDispatchId || (row.state !== "ready" && row.state !== "pending")
    || row.requestedScope?.length !== 2 || row.requestedScope[0] !== "worktree:read"
    || row.requestedScope[1] !== "worktree:write")) return;
  return { generation: s.generation, subscriptionId: s.subscriptionId, epoch: v.securityEpoch,
    runId: task.runId, taskId, revision: task.revision, projectId: run.projectId, baseRef: run.baseRef, agentId: task.agentId };
}

export function sameInput(target: InputTarget, current?: InputTarget) {
  return !!current && current.runId === target.runId && current.taskId === target.taskId
    && current.generation === target.generation && current.subscriptionId === target.subscriptionId
    && current.revision === target.revision && current.epoch === target.epoch && current.projectId === target.projectId
    && current.baseRef === target.baseRef && current.agentId === target.agentId;
}

async function ask<T>(target: InputTarget, input: object): Promise<T> {
  const { generation, subscriptionId, runId, taskId, revision } = target;
  const reply = await invoke<{ result: T } & InputTarget>("orchestration_workspace_job", {
    request: { generation, subscriptionId, runId, taskId, revision, input },
  });
  if (!fields(reply, 6) || reply.runId !== runId || reply.generation !== generation || reply.taskId !== taskId
    || reply.revision !== revision || reply.subscriptionId !== subscriptionId) throw new Error();
  return reply.result;
}

function publicSample(value: unknown) {
  if (typeof value !== "string" || value.length > 80
    || !/^[a-zA-Z0-9][a-zA-Z0-9_-]*\.(sample|example|public\.txt)$/.test(value)) return false;
  const stem = value.split(".", 1)[0].toLowerCase().replace(/[-_]/g, "");
  return !["env", "password", "passwd", "account", "profile", "credential", "key", "secret", "cookie", "access",
    "token", "auth", "private", "rsa", "ssh", "kube", "certificate", "vault", "idp", "wallet", "netrc", "login",
    "session", "bearer", "config", "settings", "proxy", "webhook"].some((term) => stem.includes(term));
}

function validate(target: InputTarget, catalog: InputCatalog) {
  if (!fields(catalog, 7) || catalog.projectId !== target.projectId || catalog.baseRef !== target.baseRef
    || catalog.agentId !== target.agentId || !sha(catalog.manifest) || typeof catalog.commit !== "string"
    || !/^[0-9a-f]{40}$/.test(catalog.commit) || /^0+$/.test(catalog.commit) || catalog.limitBytes !== 8192
    || !Array.isArray(catalog.files) || catalog.files.length > 32
    || catalog.files.some((name) => !publicSample(name))
    || new Set(catalog.files.map((v) => v.toLowerCase())).size !== catalog.files.length) throw new Error();
}

export async function listInputs(target: InputTarget) {
  const result = await ask<{ status: "list"; catalog: InputCatalog }>(target, { type: "list" });
  if (!fields(result, 2) || result.status !== "list") throw new Error();
  validate(target, result.catalog);
  return result.catalog;
}

export async function dismissInput(target: InputTarget, review: string) {
  if (!uuid(review)) throw new Error();
  const result = await ask<{ status: "dismissed"; review: string }>(target, { type: "dismiss", review });
  if (!fields(result, 2) || result.status !== "dismissed" || result.review !== review) throw new Error();
}

export async function inspectInput(target: InputTarget, catalog: InputCatalog, index: number) {
  validate(target, catalog);
  if (!Number.isSafeInteger(index) || !catalog.files[index]) throw new Error();
  const result = await ask<Read>(target, { type: "read", manifest: catalog.manifest, index, confirmed: true });
  if (!uuid(result?.review)) throw new Error();
  try {
    if (!fields(result, 8) || result.status !== "review") throw new Error();
    validate(target, result.catalog);
    if (result.index !== index || result.catalog.commit !== catalog.commit || result.catalog.manifest !== catalog.manifest
      || JSON.stringify(result.catalog.files) !== JSON.stringify(catalog.files) || !sha(result.sha256)
      || typeof result.text !== "string" || !result.text.trim() || hidden.test(result.text.replace(/\r\n|[\n\t]/g, ""))
      || !time(result.expiresAtMs) || result.expiresAtMs > Date.now() + 120000 || result.expiresAtMs <= Date.now()
      || !Number.isSafeInteger(result.bytes) || result.bytes < 1 || result.bytes > catalog.limitBytes
      || result.text.length > catalog.limitBytes) throw new Error();
    const bytes = new TextEncoder().encode(result.text);
    if (bytes.length !== result.bytes || new TextDecoder("utf-8", { fatal: true }).decode(bytes) !== result.text) {
      throw new Error();
    }
    const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
    const value = Array.from(digest, (v) => v.toString(16).padStart(2, "0")).join("");
    if (value !== result.sha256 || result.expiresAtMs <= Date.now()) throw new Error();
    return { ...result, target };
  } catch {
    void dismissInput(target, result.review).catch(() => {});
    throw new Error();
  }
}

export function inputDecision(view: InputReview, confirmed: boolean, disclosed: boolean): InputDecision | undefined {
  if (!confirmed || !disclosed || view.expiresAtMs <= Date.now()) return;
  return { target: view.target, expiresAtMs: view.expiresAtMs, grant: {
    taskId: view.target.taskId, index: view.index, review: view.review, manifest: view.catalog.manifest,
    sha256: view.sha256, confirmed, public: disclosed,
  } };
}

export function inputGrant(input: InputDecision, current?: InputTarget) {
  const g = input.grant;
  if (!sameInput(input.target, current) || !fields(g, 7) || !uuid(g.review) || !sha(g.manifest) || !sha(g.sha256)
    || !time(input.expiresAtMs) || input.expiresAtMs <= Date.now() || input.expiresAtMs > Date.now() + 120000
    || !Number.isSafeInteger(g.index) || g.index < 0 || g.index >= 32 || g.confirmed !== true || g.public !== true
    || g.taskId !== current?.taskId) return;
  return { taskId: g.taskId, review: g.review, manifest: g.manifest, index: g.index,
    sha256: g.sha256, confirmed: true, public: true };
}

export function inputAcknowledged(input: InputDecision, reply?: Record<string, unknown>) {
  const data = reply?.worktreeInput as Record<string, unknown> | undefined;
  const g = input.grant;
  return fields(reply, 4) && reply?.runId === input.target.runId && reply?.decision === "approve"
    && reply?.affectedTasks === 3 && fields(data, 6) && data?.status === "approved" && data.copied === false
    && data.taskId === g.taskId && data.manifest === g.manifest && data.sha256 === g.sha256 && data.index === g.index;
}
