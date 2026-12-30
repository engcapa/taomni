import { invoke } from "@tauri-apps/api/core";
import { parseDirectory, type DirectoryPage, type DirectoryTarget } from "./fileList";
import { fields, time } from "./workerOperation";

export interface DirectoryBinding extends DirectoryTarget {
  generation: string;
  subscriptionId: string;
  revision: string;
}

export type DirectoryStatus = {
  mode: "plan" | "restricted" | "withdrawn";
  recordedAtMs: number;
  receipt: string;
  canRestrict: boolean;
  entries: number | null;
};

type Restrict = { type: "restrict"; entries: DirectoryPage["entries"]; cursor: string; path: string };
export type DirectoryChoice = Restrict | { type: "withdraw" };
export type DirectoryReview = {
  binding: DirectoryBinding;
  original: DirectoryStatus;
  choice: DirectoryChoice;
  review: string;
  expiresAtMs: number;
};

const hex = (s: unknown): s is string => typeof s === "string" && /^[0-9a-f]{64}$/.test(s);
const count = (n: number | null): n is number => typeof n === "number" && Number.isInteger(n) && n >= 0 && n <= 32;
const total = (choice: DirectoryChoice) => choice.type === "restrict" ? choice.entries.length : null;

export function completeDirectory(binding: DirectoryBinding, page?: DirectoryPage): Restrict | null {
  if (!page || page.offset !== 0 || page.nextOffset !== null
    || !parseDirectory(page, { runId: binding.runId, taskId: binding.taskId, dispatchId: binding.dispatchId, path: page.path })) return null;
  return { type: "restrict", path: page.path, cursor: page.review,
    entries: page.entries.map(({ name, kind }) => ({ name, kind })) };
}

async function request<T>(source: DirectoryBinding, directoryScope: object, phase: string, size: number) {
  const { generation, subscriptionId, runId, taskId, dispatchId, revision } = source;
  if (![generation, subscriptionId, runId, taskId, dispatchId].every((s) => typeof s === "string" && s.length && s.length <= 256)
    || typeof revision !== "string" || !/^[1-9]\d{0,18}$/.test(revision)) throw new Error();
  const reply = await invoke<T & DirectoryBinding & { phase: string }>("orchestration_workspace_job", { request: {
    generation, subscriptionId, runId, taskId, dispatchId, revision, directoryScope,
  } });
  if (!fields(reply, size) || reply.phase !== phase || reply.generation !== generation
    || reply.subscriptionId !== subscriptionId || reply.runId !== runId || reply.taskId !== taskId
    || reply.dispatchId !== dispatchId || reply.revision !== revision) throw new Error();
  return reply;
}

export async function directoryStatus(source: DirectoryBinding): Promise<DirectoryStatus> {
  const result = await request<DirectoryStatus>(source, { type: "status" }, "status", 12);
  const { mode, receipt, recordedAtMs, entries, canRestrict } = result;
  if ((mode !== "plan" && mode !== "restricted" && mode !== "withdrawn")
    || !hex(receipt) || !time(recordedAtMs) || recordedAtMs > Date.now()
    || typeof canRestrict !== "boolean" || (mode !== "plan" && canRestrict)
    || (mode === "restricted" ? !count(entries) : entries !== null)) throw new Error();
  return { mode, receipt, recordedAtMs, entries, canRestrict };
}

type Related = { review: string; previous: string; action: DirectoryChoice["type"]; entries: number | null };
const waiting = new WeakMap<DirectoryReview, string>();

function validChoice(source: DirectoryBinding, choice: DirectoryChoice) {
  if (choice?.type === "withdraw") return fields(choice, 1);
  if (!fields(choice, 4) || choice.type !== "restrict") return false;
  const { runId, taskId, dispatchId } = source;
  const { cursor, path, entries } = choice;
  if (typeof path !== "string" || !Array.isArray(entries)) return false;
  return !!parseDirectory({ runId, taskId, dispatchId, action: "fs.list", path, entries,
    review: cursor, offset: 0, nextOffset: null }, { runId, taskId, dispatchId, path });
}

export async function reviewDirectory(
  binding: DirectoryBinding, original: DirectoryStatus, choice: DirectoryChoice,
): Promise<DirectoryReview> {
  if (original.mode === "withdrawn" || !validChoice(binding, choice) || !hex(original.receipt)
    || (choice.type === "restrict" && (original.mode !== "plan" || !original.canRestrict))) throw new Error();
  const sealed = structuredClone({ binding, original, choice });
  const result = await request<Related & { expiresAtMs: number }>(
    sealed.binding, { type: "review", receipt: sealed.original.receipt, choice: sealed.choice }, "review", 12,
  );
  const now = Date.now();
  if (result.action !== sealed.choice.type || result.previous !== sealed.original.receipt
    || !hex(result.review) || result.review === result.previous || result.entries !== total(sealed.choice)
    || !time(result.expiresAtMs) || result.expiresAtMs <= now || result.expiresAtMs > now + 60_000) throw new Error();
  const item = { ...sealed, review: result.review, expiresAtMs: result.expiresAtMs };
  waiting.set(item, JSON.stringify(item));
  return item;
}

export async function dismissDirectory(review: DirectoryReview) {
  const saved = waiting.get(review);
  if (!waiting.delete(review)) return;
  if (saved !== JSON.stringify(review)) throw new Error();
  const data = await request<{ review: string }>(review.binding, {
    type: "dismiss", review: review.review,
  }, "dismissed", 8);
  if (data.review !== review.review) throw new Error();
}

export async function applyDirectory(review: DirectoryReview): Promise<DirectoryStatus> {
  const saved = waiting.get(review);
  if (!waiting.delete(review) || saved !== JSON.stringify(review) || review.expiresAtMs <= Date.now()) throw new Error();
  const { binding, choice, original } = review;
  const action = choice.type;
  const entries = total(choice);
  const value = await request<Related & { receipt: string; recordedAtMs: number }>(binding, {
    type: "apply", choice, receipt: original.receipt, review: review.review, confirmed: true,
  }, "committed", 13);
  if (value.action !== action || value.review !== review.review || value.previous !== original.receipt
    || !hex(value.receipt) || value.receipt === value.previous || value.entries !== entries
    || !time(value.recordedAtMs) || value.recordedAtMs < original.recordedAtMs
    || value.recordedAtMs > Date.now() || value.recordedAtMs >= review.expiresAtMs) throw new Error();
  // Only the authoritative readback may replace the displayed scope.
  const current = await directoryStatus(binding);
  if (current.mode !== (action === "restrict" ? "restricted" : "withdrawn")
    || current.receipt !== value.receipt || current.recordedAtMs !== value.recordedAtMs
    || current.entries !== entries || current.canRestrict) throw new Error();
  return current;
}
