import { orchestrationRequest, type OrchestrationTask } from "./ipc";

export const copyCapability = "clipboard.taskReference";
export const copyLifetime = 60_000;

export interface TaskReference {
  generation: string;
  subscriptionId: string;
  runId: string;
  revision: string;
  createdAtMs: number;
  updatedAtMs: number;
}

const generated = (s: string, prefix: string) => typeof s === "string" && s.startsWith(prefix)
  && /^[0-9a-f]{12}4[0-9a-f]{3}[89ab][0-9a-f]{15}$/.test(s.slice(prefix.length));

export function copyTarget(task: OrchestrationTask, generation: string, subscriptionId: string): TaskReference | null {
  const { id, runId, revision, createdAtMs, updatedAtMs } = task;
  if (!generation || !subscriptionId || !generated(runId, "run-") || !generated(id, "task-")
    || typeof revision !== "string" || !/^[1-9]\d*$/.test(revision) || !Number.isSafeInteger(Number(revision))
    || !Number.isSafeInteger(createdAtMs) || !Number.isSafeInteger(updatedAtMs)
    || createdAtMs <= 0 || updatedAtMs < createdAtMs || updatedAtMs > Date.now()) return null;
  return { generation, subscriptionId, runId, revision, createdAtMs, updatedAtMs };
}

export type CopyResult = "written" | "unknown" | "expired";

export async function copyReviewedId(
  task: OrchestrationTask, reference: TaskReference, reviewedAtMs: number,
): Promise<CopyResult> {
  const now = Date.now();
  const original = copyTarget(task, reference.generation, reference.subscriptionId);
  if (!original || JSON.stringify(original) !== JSON.stringify(reference) || !Number.isSafeInteger(reviewedAtMs)
    || reviewedAtMs < reference.updatedAtMs || now < reviewedAtMs || now - reviewedAtMs >= copyLifetime) return "expired";
  const id = "task-copy-" + crypto.randomUUID();
  // Use the existing desktop-only, person-confirmed action. Never request
  // clipboard contents, retry a write or interpret a redacted echo as success.
  const reply = await orchestrationRequest("domain.execute", {
    action: "clipboard.write_text", text: task.id, humanConfirmed: true,
    taskReference: { ...original, reviewedAtMs },
  }, id);
  const result = reply?.result;
  if (reply?.ok !== true || reply.requestId !== id || typeof reply.seq !== "string"
    || !/^[1-9]\d{0,19}$/.test(reply.seq) || BigInt(reply.seq) > 0xffffffffffffffffn
    || Object.keys(reply).length !== 4 || !result || typeof result !== "object" || Array.isArray(result)
    || Object.keys(result).length !== 3 || result.written !== true || result.sanitized !== false
    || result.bytes !== task.id.length) return "unknown";
  return "written";
}
