import { sftpTextAction, validDatabaseRoute, type DatabaseRecord, type DatabaseRoute } from "./databaseSession";
import { checkedRemoteStart, readRemoteCatalog, validPublicText, type PublicTextTarget } from "./remoteSession";
import { operationApi, time, uuid, type OperationBinding } from "./workerOperation";

const api = operationApi("orchestration_remote_session");
const validDeadline = (at: number) => time(at) && at > Date.now() && at <= Date.now() + 90000;

export async function startPublicText(binding: OperationBinding, review: string, target: PublicTextTarget,
  changed: boolean, previous: DatabaseRecord[]) {
  if (!binding.dispatchId || !uuid(review) || !validPublicText(target) || typeof changed !== "boolean") throw new Error();
  const notBeforeMs = Date.now();
  const result = await api.request<{
    status: string; operationId: string; review: string; expiresAtMs: number; publicTextTarget: string;
  }>(binding, {
    type: "start", review, confirmed: true, ...(changed ? { acknowledgeHostChange: true } : {}),
    acknowledgePublicText: { confirmed: true, targetRef: target.targetRef },
  }, 5);
  if (result.publicTextTarget !== target.targetRef) throw new Error();
  return checkedRemoteStart(binding, review, previous, notBeforeMs, result);
}

export interface TextReview extends OperationBinding {
  status: "publicTextReview";
  operationId: string;
  expiresAtMs: number;
  view: string;
  agentId: string;
  route: DatabaseRoute;
  target: PublicTextTarget;
  text: string;
  bytes: number;
  sha256: string;
}

async function verifyBytes(value: TextReview) {
  const { target, text, bytes, sha256 } = value;
  if (!validPublicText(target) || bytes !== target.ssh.bytes || sha256 !== target.ssh.fileSha256
    || typeof text !== "string" || !text.trim() || text.length > 4096 || text.includes("@") || text.includes("://")
    || /[^\n -~\p{L}\p{N}\u3001-\u301f\uff01-\uff5e]|[\u115f\u1160\u3164\uffa0]/u.test(text)) throw new Error();
  const encoder = new TextEncoder();
  const lines = text.replace(/\n$/, "").split("\n");
  if (lines.length > 64 || lines.some((s) => encoder.encode(s).length > 256)) throw new Error();
  const data = encoder.encode(text);
  if (data.length !== bytes) throw new Error();
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", data));
  if (Array.from(hash, (v) => v.toString(16).padStart(2, "0")).join("") !== sha256) throw new Error();
}

export async function readText(binding: OperationBinding, record: DatabaseRecord, agent: string): Promise<TextReview> {
  if (!binding.dispatchId || binding.dispatchId !== record.dispatchId || !uuid(record.operationId)
    || record.state !== "reading" || record.textPhase !== "awaitingText" || !validDeadline(record.expiresAtMs)) throw new Error();
  const result = await api.request<TextReview>(binding, { type: "previewPublicText", operationId: record.operationId }, 10);
  if (result.status !== "publicTextReview" || result.operationId !== record.operationId || !uuid(result.view)
    || result.agentId !== agent || !validDatabaseRoute(result.route) || result.expiresAtMs !== record.expiresAtMs
    || !validDeadline(result.expiresAtMs)) throw new Error();
  await verifyBytes(result);
  const { targets } = await readRemoteCatalog(binding, sftpTextAction);
  const row = targets.find((t) => t.targetRef === result.target.targetRef);
  if (!row || !validPublicText(row) || !validDeadline(result.expiresAtMs)
    || (Object.keys(row) as (keyof PublicTextTarget)[]).some((k) =>
      JSON.stringify(row[k]) !== JSON.stringify(result.target[k]))) throw new Error();
  return result;
}

// Reuse only the original operation and a single-use display ticket.
// The second approval must never echo text or supply any host/path.
export async function authorizeText(binding: OperationBinding, review: TextReview) {
  if (!binding.dispatchId || binding.dispatchId !== review.dispatchId || binding.generation !== review.generation
    || binding.taskId !== review.taskId || !uuid(review.view) || !uuid(review.operationId)
    || review.status !== "publicTextReview" || !validPublicText(review.target)
    || review.bytes !== review.target.ssh.bytes || review.sha256 !== review.target.ssh.fileSha256
    || !validDeadline(review.expiresAtMs)) throw new Error();
  const result = await api.request<{
    status: string; operationId: string; expiresAtMs: number; view: string; targetRef: string;
  }>(binding, {
    type: "authorizePublicText", operationId: review.operationId,
    consent: { view: review.view, targetRef: review.target.targetRef, bytes: review.bytes,
      sha256: review.sha256, confirmed: true, authorizeRecheck: true },
  }, 5);
  if (result.status !== "checkingText" || result.operationId !== review.operationId || result.view !== review.view
    || result.targetRef !== review.target.targetRef || result.expiresAtMs !== review.expiresAtMs
    || !validDeadline(result.expiresAtMs)) throw new Error();
}

export function textStatus(item: DatabaseRecord) {
  if (item.textPhase === "awaitingText") return "orchestration.sftpTextAwaiting";
  if (item.textPhase === "checkingText") return "orchestration.sftpTextChecking";
  if (item.state === "ready") return "orchestration.sftpTextReady";
  if (item.state === "consumed") return "orchestration.sftpTextConsumed";
  if (item.state === "failed") return "orchestration.sftpTextFailed";
  if (item.state === "reading") return "orchestration.sftpTextReading";
  return undefined;
}
