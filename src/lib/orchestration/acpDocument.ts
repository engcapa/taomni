import { invoke } from "@tauri-apps/api/core";
import { fields, time, uuid } from "./workerOperation";

export interface DocumentTarget {
  generation: string;
  runId: string;
  taskId: string;
  peerRef: string;
}

export interface DocumentPreview extends DocumentTarget {
  review: string;
  relative: string;
  text: string;
  bytes: number;
  digest: string;
  issuedAtMs: number;
  expiresAtMs: number;
}

// Keep the path and content out of the store and the run.approve payload.
export interface DocumentDecision extends DocumentTarget {
  revision: string;
  epoch: number;
  review: string;
  digest: string;
  confirmed: true;
  expiresAtMs: number;
}

export function documentWindow(issued: number, expires: number) {
  const now = Date.now();
  return time(issued) && time(expires) && issued <= now && now < expires && expires - issued === 120_000;
}

export function approveDocument(
  decision: DocumentDecision, current: DocumentTarget, revision: string, epoch: number,
) {
  const { review, digest, confirmed, expiresAtMs } = decision;
  if (decision.taskId !== current.taskId || decision.runId !== current.runId || decision.peerRef !== current.peerRef
    || decision.generation !== current.generation || decision.revision !== revision || decision.epoch !== epoch
    || !documentWindow(expiresAtMs - 120_000, expiresAtMs) || !uuid(review) || confirmed !== true
    || typeof digest !== "string" || !/^[a-f0-9]{64}$/.test(digest)) return null;
  return { review, digest, confirmed };
}

function safeRelative(name: string) {
  if (typeof name !== "string" || name.length > 512 || !/\.(?:txt|md|rs|py|ts|tsx|js|go|c|h|cpp)$/.test(name)
    || /[\\:*?"<>|\p{Cc}\p{Cf}]/u.test(name)) return false;
  const parts = name.split("/");
  return parts.length <= 16 && parts.every((part) => part && !part.startsWith(".")
    && part.trim() === part && !part.endsWith(".") && new TextEncoder().encode(part).length <= 160);
}

export async function removeDocument(target: DocumentTarget, review: string) {
  const result = await invoke<{ dismissed: boolean }>("orchestration_acp_document", {
    request: { ...target, dismiss: review },
  });
  if (!fields(result, 1) || result.dismissed !== true) throw new Error();
}

export async function chooseDocument(target: DocumentTarget) {
  const receipt = await invoke<DocumentPreview | null>("orchestration_acp_document", { request: target });
  if (receipt === null) return null;
  if (!fields(receipt, 11) || receipt.generation !== target.generation || receipt.runId !== target.runId
    || receipt.taskId !== target.taskId || receipt.peerRef !== target.peerRef || !uuid(receipt.review)
    || !safeRelative(receipt.relative) || typeof receipt.text !== "string" || !receipt.text.trim()
    || receipt.text.length > 16_384 || /[\p{Cc}\p{Cf}]/u.test(receipt.text.replace(/\r\n|[\n\t]/g, ""))
    || !documentWindow(receipt.issuedAtMs, receipt.expiresAtMs)) throw new Error();
  const data = new TextEncoder().encode(receipt.text);
  if (data.byteLength !== receipt.bytes || data.byteLength > 16_384
    || new TextDecoder("utf-8", { fatal: true }).decode(data) !== receipt.text) throw new Error();
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", data));
  if (Array.from(hash, (n) => n.toString(16).padStart(2, "0")).join("") !== receipt.digest
    || !documentWindow(receipt.issuedAtMs, receipt.expiresAtMs)) throw new Error();
  return receipt;
}
