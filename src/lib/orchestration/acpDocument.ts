import { invoke } from "@tauri-apps/api/core";
import { fields, time, uuid } from "./workerOperation";

export interface ReviewedFile {
  ordinal: number;
  relative: string;
  text: string;
  bytes: number;
  digest: string;
}

export interface WorkspacePreview extends DocumentTarget {
  review: string;
  reviewRef: string;
  entries: ReviewedFile[];
  bytes: number;
  digest: string;
  issuedAtMs: number;
  expiresAtMs: number;
}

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
  // Renderer-only lifetime check. approveDocument explicitly projects the
  // fields accepted by Core and never forwards this callback.
  current(): boolean;
  revision: string;
  epoch: number;
  workspace?: {
    reviewRef: string;
    entries: { ordinal: number; digest: string; confirmed: true }[];
  };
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
  decision: DocumentDecision, current: DocumentTarget, revision: string, epoch: number, snapshot = false,
) {
  const { review, digest, confirmed, expiresAtMs } = decision;
  if (typeof decision.current !== "function" || !decision.current()
    || decision.taskId !== current.taskId || decision.runId !== current.runId || decision.peerRef !== current.peerRef
    || decision.generation !== current.generation || decision.revision !== revision || decision.epoch !== epoch
    || !documentWindow(expiresAtMs - 120_000, expiresAtMs) || !uuid(review) || confirmed !== true
    || typeof digest !== "string" || !/^[a-f0-9]{64}$/.test(digest)) return null;
  const bundle = decision.workspace;
  if (!snapshot) return bundle === undefined ? { review, digest, confirmed } : null;
  if (!bundle || !fields(bundle, 2) || !hash(bundle.reviewRef) || !Array.isArray(bundle.entries)
    || bundle.entries.length < 2 || bundle.entries.length > 8
    || !bundle.entries.every((entry, i) => fields(entry, 3) && entry.ordinal === i + 1
      && entry.confirmed === true && hash(entry.digest))) return null;
  return { review, digest, confirmed, entries: bundle.entries.map((entry) => ({
    ordinal: entry.ordinal, digest: entry.digest, confirmed: true as const,
  })) };
}

function hash(value: string) {
  return typeof value === "string" && /^[a-f0-9]{64}$/.test(value);
}

export function acknowledgedDocument(raw: unknown, decision: Pick<DocumentDecision, "workspace"> | undefined) {
  const result = raw as { acpDocumentReviewed?: unknown; acpWorkspaceReviewed?: { files: number; reviewRef: string } } | undefined;
  const actual = result?.acpWorkspaceReviewed;
  if (!decision) return result?.acpDocumentReviewed === undefined && actual === undefined;
  if (result?.acpDocumentReviewed !== true) return false;
  const expected = decision.workspace;
  return expected ? !!actual && fields(actual, 2) && actual.files === expected.entries.length
    && actual.reviewRef === expected.reviewRef : actual === undefined;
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

async function digestText(text: string) {
  const bytes = new TextEncoder().encode(text);
  const result = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
  return Array.from(result, (n) => n.toString(16).padStart(2, "0")).join("");
}

export async function chooseWorkspace(target: DocumentTarget): Promise<WorkspacePreview | null> {
  const view = await invoke<Omit<WorkspacePreview, "reviewRef"> | null>("orchestration_acp_document", { request: target });
  if (view === null) return null;
  if (!fields(view, 10) || view.generation !== target.generation || view.runId !== target.runId || view.taskId !== target.taskId
    || view.peerRef !== target.peerRef || !uuid(view.review) || !documentWindow(view.issuedAtMs, view.expiresAtMs)
    || !hash(view.digest) || !Array.isArray(view.entries) || view.entries.length < 2 || view.entries.length > 8) throw new Error();
  let total = 0;
  const names = new Set<string>();
  const proof = [];
  for (const [index, file] of view.entries.entries()) {
    if (!fields(file, 5) || file.ordinal !== index + 1 || !safeRelative(file.relative) || !hash(file.digest)
      || new TextEncoder().encode(file.relative).length > 512 || names.has(file.relative.toLowerCase())
      || typeof file.text !== "string" || !file.text.trim() || file.text.length > 16_384
      || /[\p{Cc}\p{Cf}]/u.test(file.text.replace(/\r\n|[\n\t]/g, ""))) throw new Error();
    names.add(file.relative.toLowerCase());
    const data = new TextEncoder().encode(file.text);
    total += data.byteLength;
    if (data.byteLength !== file.bytes || data.byteLength > 16_384 || total > 32_768
      || new TextDecoder("utf-8", { fatal: true }).decode(data) !== file.text || await digestText(file.text) !== file.digest) {
      throw new Error();
    }
    proof.push([file.ordinal, file.relative, file.bytes, file.digest]);
  }
  const reviewRef = await digestText(view.review);
  if (view.bytes !== total || await digestText(JSON.stringify(["taomni.acp.workspace.v1", proof])) !== view.digest
    || !documentWindow(view.issuedAtMs, view.expiresAtMs)) throw new Error();
  return { ...view, reviewRef };
}
