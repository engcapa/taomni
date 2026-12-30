// Renderer-only samples. No Git, real files or successful dispatch.
import type { OrchestrationTask } from "../../lib/orchestration/ipc";

const first = "T-141";
const runId = "run-billing-1";
const projectId = "/qa/projects/analysis";
const manifest = "a".repeat(64);
const texts = ["Local demo sample\nKeep this public.", "第二份公开样例\nmode = offline"];
let pending: { review: string; subscriptionId: string } | undefined;

export function sampleTask(task: OrchestrationTask): Partial<OrchestrationTask> {
  if (task.runId !== runId) return {};
  const phase = task.id === first ? "analyze" : task.id === "T-142" ? "implement" : "verify";
  return { branch: "task/" + runId + "/" + phase, planOnly: true, parentTaskId: null, activeDispatchId: null,
    dispatchState: null, slotHeld: false, state: phase === "analyze" ? "ready" : "pending", uiKind: "work",
    agentId: phase === "verify" ? "Codex" : "Claude Code", attemptCount: 0,
    requestedScope: ["worktree:read", "worktree:write"], revision: "1" };
}

export async function samplePreview(args: Record<string, unknown>, generation: string) {
  const query = new URLSearchParams(location.search);
  if (query.get("fleetFixture") !== "worktree-input") throw new Error();
  const { input, ...binding } = args.request as { generation: string; runId: string; taskId: string;
    subscriptionId: string; revision: string; input: {
      type: string; manifest?: string; index?: number; confirmed?: boolean; review?: string;
    } };
  if (binding.generation !== generation || binding.taskId !== first || binding.runId !== runId
    || binding.revision !== "1" || !binding.subscriptionId) throw new Error();
  const catalog = { agentId: "Claude Code", baseRef: "main", commit: "b".repeat(40), projectId,
    manifest, limitBytes: 8192, files: query.has("noSamples") ? [] : ["local.sample", "other.example"] };
  if (input.type === "list") return { ...binding, result: { status: "list", catalog } };
  if (input.type === "dismiss" && pending && pending.subscriptionId === binding.subscriptionId && input.review === pending.review) {
    pending = undefined;
    return { ...binding, result: { status: "dismissed", review: input.review } };
  }
  if (input.type !== "read" || input.index === undefined || !catalog.files[input.index]
    || !input.confirmed || input.manifest !== manifest || query.has("changed")) throw new Error();
  const text = texts[input.index];
  const bytes = new TextEncoder().encode(text);
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
  const sha256 = Array.from(hash, (v) => v.toString(16).padStart(2, "0")).join("");
  pending = { subscriptionId: binding.subscriptionId, review: crypto.randomUUID() };
  return { ...binding, result: { status: "review", text, bytes: bytes.length, sha256,
    index: input.index, review: pending.review, expiresAtMs: Date.now() + 120000, catalog } };
}
