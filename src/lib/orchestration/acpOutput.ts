import { readAcpPeer } from "./acpPeer";
import type { OrchestrationTask } from "./ipc";
import { safeModelText } from "./plainModelText";

export type OutputTarget = {
  generation: string;
  runId: string;
  taskId: string;
  dispatchId: string;
  revision: string;
  peerRef: string;
};

export type OfflineAnswer = OutputTarget & {
  status: "textReady";
  messages: string[];
  expiresAtMs: number;
  review: string;
};

export function outputTarget(generation: string, task: OrchestrationTask | undefined, configured: unknown): OutputTarget | null {
  const peer = readAcpPeer(configured);
  if (!generation || !peer?.isolation || !task || task.agentId !== "acp-v2" || task.acpOutputPeerRef !== peer.peerRef
    || task.planOnly !== false || !task.runId || !task.id || !task.activeDispatchId || task.parentTaskId != null
    || task.attemptCount !== 1 || task.slotHeld !== false || task.state !== "running" || task.dispatchState !== "active"
    || task.requestedScope?.length !== 1 || task.requestedScope[0] !== "worktree:read"
    || typeof task.revision !== "string" || !/^[1-9][0-9]{0,18}$/.test(task.revision)
    || task.acpRecovery || task.acpBackground || task.acpInterruption || task.acpResident) return null;
  return { generation, runId: task.runId, taskId: task.id, dispatchId: task.activeDispatchId,
    revision: task.revision, peerRef: peer.peerRef };
}

const fields = ["generation", "runId", "taskId", "dispatchId", "revision", "peerRef"] as const;

function matches(value: unknown, target: OutputTarget, extra: string[]): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value)
    && Object.keys(value).length === fields.length + extra.length
    && fields.every((key) => Object.hasOwn(value, key) && (value as OutputTarget)[key] === target[key])
    && extra.every((key) => Object.hasOwn(value, key));
}

export function validOutput(value: unknown, target: OutputTarget, now = Date.now()): value is OfflineAnswer {
  if (!matches(value, target, ["status", "messages", "review", "expiresAtMs"]) || value.status !== "textReady"
    || typeof value.review !== "string" || !/^[a-f0-9]{64}$/.test(value.review)
    || typeof value.expiresAtMs !== "number" || !Number.isSafeInteger(value.expiresAtMs)
    || value.expiresAtMs <= now || value.expiresAtMs > now + 300_000
    || !Array.isArray(value.messages) || !value.messages.length || value.messages.length > 8) return false;
  const safe = (text: unknown) => safeModelText(text, 32768) && !/[\ud800-\udfff]/u.test(text)
    && !/(?:vault:|[?&](?:sig|x-amz-signature|x-goog-signature|access_token)=)/i.test(text)
    && !/(?:password|passwd|secret|token|api[_-]?key|access[_-]?key|authorization|cookie)["']?\s*[:=]\s*\S/i.test(text)
    && !/\b(?:basic|bearer)\s+\S{6,}/i.test(text);
  for (const message of value.messages) if (!safe(message)) return false;
  return safe(value.messages.join(""));
}

export function sameOutput(value: unknown, answer: OfflineAnswer): boolean {
  return validOutput(value, answer) && value.review === answer.review && value.expiresAtMs === answer.expiresAtMs
    && value.messages.length === answer.messages.length && value.messages.every((text, i) => text === answer.messages[i]);
}

export function outputReceipt(value: unknown, answer: OfflineAnswer, accepted: boolean) {
  return matches(value, answer, ["status", "review", "outcome"]) && value.status === "reportAccepted"
    && value.review === answer.review && value.outcome === (accepted ? "succeeded" : "failed");
}
