import { invoke } from "@tauri-apps/api/core";
import { fields, time, uuid } from "./workerOperation";

export const expiryStates = {
  available: "orchestration.copyAvailable",
  staged: "orchestration.copyStaged",
  missing: "orchestration.copyMissing",
  blocked: "orchestration.copyBlocked",
  retained: "orchestration.copyRetained",
} as const;
export interface UndoCopy {
  id: string;
  taskId: string;
  copy: "beforeEdit" | "beforeUndo";
  state: keyof typeof expiryStates;
  eligibleAtMs: number;
  bytes: number | null;
}

type Binding = { runId: string; generation: string };
export type UndoPage = Binding & {
  status: "preview";
  previewId: string;
  expiresAtMs: number;
  contentDays: number;
  items: UndoCopy[];
  more: boolean;
};

async function call<T>(binding: Binding, command: { type: string; [key: string]: unknown }, size: number) {
  const result = await invoke<T & Binding>("orchestration_document_expiry", { request: { ...binding, command } });
  if (!fields(result, size + 2) || result.runId !== binding.runId || result.generation !== binding.generation) throw new Error();
  return result;
}

export function selectable(row: UndoCopy) {
  return row.state === "available" || row.state === "staged" || row.state === "missing";
}

function valid(row: UndoCopy) {
  if (!fields(row, 6) || !uuid(row.id) || typeof row.taskId !== "string" || !/^[a-zA-Z0-9_-]{1,256}$/.test(row.taskId)
    || (row.copy !== "beforeEdit" && row.copy !== "beforeUndo")
    || typeof row.state !== "string" || !Object.hasOwn(expiryStates, row.state)
    || !time(row.eligibleAtMs) || (selectable(row) && row.eligibleAtMs > Date.now())) return false;
  if (row.state === "available" || row.state === "staged") {
    return row.bytes !== null && Number.isInteger(row.bytes) && row.bytes >= 0 && row.bytes <= 2097152;
  }
  return row.bytes === null;
}

function validPage(binding: Binding, page: UndoPage) {
  if (!fields(page, 8) || page.runId !== binding.runId || page.generation !== binding.generation
    || page.status !== "preview" || !uuid(page.previewId) || !time(page.expiresAtMs) || page.expiresAtMs <= Date.now()
    || page.expiresAtMs > Date.now() + 60000 || !Number.isInteger(page.contentDays) || page.contentDays < 30 || page.contentDays > 3650
    || typeof page.more !== "boolean" || !Array.isArray(page.items) || page.items.length > 10
    || (page.more && page.items.length !== 10) || !page.items.every(valid)
    || page.items.some((item, i) => i > 0 && page.items[i - 1].id >= item.id)) return false;
  return true;
}

export async function readUndoCopies(binding: Binding, before?: UndoPage) {
  if (before && (!before.more || !validPage(binding, before))) throw new Error();
  const command = before ? { type: "next", previewId: before.previewId } : { type: "preview" };
  const page = await call<UndoPage>(binding, command, 6);
  if (!validPage(binding, page) || (before && (before.previewId === page.previewId || page.contentDays !== before.contentDays
      || page.items.some((item) => item.id <= before.items[before.items.length - 1].id)))) throw new Error();
  return page;
}

export async function dismissCopies(binding: Binding, previewId: string) {
  if (!uuid(previewId)) throw new Error();
  const result = await call<{ status: string; previewId: string }>(binding, { type: "dismiss", previewId }, 2);
  if (result.status !== "dismissed" || result.previewId !== previewId) throw new Error();
}

export async function retireCopy(binding: Binding, page: UndoPage, id: string) {
  if (!validPage(binding, page)) throw new Error();
  const row = page.items.find((item) => item.id === id);
  if (!row || !selectable(row)) throw new Error();
  const receipt = await call<{ previewId: string; status: string; id: string; operationId: string }>(
    binding, { type: "apply", previewId: page.previewId, id, confirmed: true }, 4);
  if (receipt.previewId !== page.previewId || receipt.id !== id || !uuid(receipt.operationId)
    || receipt.status !== (row.state === "missing" ? "absenceRecorded" : "removed")) throw new Error();
  return receipt.status;
}
