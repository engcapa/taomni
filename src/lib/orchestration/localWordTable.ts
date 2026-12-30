// DOCX never reuses a sheet decision, a Worker plan or a path from JavaScript.
import { invoke } from "@tauri-apps/api/core";
import { checkedCells, parseArea, safeWorkbookSequence, safeWorkbookText, type Cell, type Owner } from "./localWorkbook";
import { fields, time, uuid } from "./workerOperation";

export const wordTableCapability = "viewer.ownerWordTable";
interface Bound { kind: "wordTable"; context: string; review: string; expiresAtMs: number }
export interface WordTable { index: number; rows: number; columns: number }
export interface DocumentTables extends Bound { name: string; digest: string; bytes: number; tables: WordTable[] }
export interface TableReview extends Bound {
  decision: string;
  table: WordTable;
  range: string;
  width: number;
  height: number;
}

export type WordTableCommand =
  | { type: "choose" }
  | { type: "reviewTable"; review: string; table: number; range: string }
  | { type: "read"; review: string; decision: string; confirmed: true; privateOnly: true }
  | { type: "reveal"; review: string; decision: string }
  | { type: "check"; review: string }
  | { type: "clear"; review?: string };

export type WordTableRequest = Owner & { kind: "wordTable"; command: WordTableCommand };

async function request<T>(owner: Owner, command: WordTableCommand) {
  const { generation, subscriptionId, context } = owner;
  if (!generation || !subscriptionId || subscriptionId.length > 128 || !uuid(context)) throw new Error();
  const request: WordTableRequest = { generation, subscriptionId, context, command, kind: "wordTable" };
  const reply = await invoke<T & { context: string; kind: "wordTable" }>("orchestration_local_workbook", { request });
  if (reply?.kind !== "wordTable" || reply.context !== context) throw new Error();
  return reply;
}

function current(expires: number) {
  const now = Date.now();
  return time(expires) && expires > now && expires <= now + 120000;
}

function dimensions(table: WordTable, index: number) {
  return fields(table, 3) && table.index === index && Number.isInteger(table.rows) && Number.isInteger(table.columns)
    && table.rows >= 1 && table.rows <= 256 && table.columns >= 1 && table.columns <= 32;
}

function matches(a: WordTable, b: WordTable) {
  return dimensions(a, b.index) && a.rows === b.rows && a.columns === b.columns;
}

const encoder = new TextEncoder();

export type WordFile = Pick<DocumentTables, "name" | "digest" | "bytes" | "tables">;

function valid(owner: Owner, file: DocumentTables) {
  return fields(file, 8) && file.kind === "wordTable" && owner.context === file.context
    && uuid(file.review) && file.review !== file.context && current(file.expiresAtMs) && wordFileInfo(file);
}

export function wordFileInfo(file: WordFile) {
  if (!safeWorkbookText(file.name) || !/\.docx$/i.test(file.name) || encoder.encode(file.name).length > 160
    || /^[. ]|^~\$|[\\/?:*"|]/.test(file.name) || !Number.isSafeInteger(file.bytes)
    || file.bytes <= 0 || file.bytes > 4194304 || typeof file.digest !== "string" || !/^[0-9a-f]{64}$/.test(file.digest)
    || !Array.isArray(file.tables) || file.tables.length < 1 || file.tables.length > 8) return false;
  let count = 0;
  for (const [i, table] of file.tables.entries()) {
    if (!dimensions(table, i + 1)) return false;
    count += table.columns * table.rows;
  }
  return count <= 2048;
}

export function wordArea(value: string, table: WordTable | undefined) {
  const shape = parseArea(value);
  if (!table || !shape) return;
  const end = /^([A-Z]{1,2})([1-9]\d{0,2})$/.exec(shape.addresses[shape.addresses.length - 1]);
  if (!end || Number(end[2]) > table.rows) return;
  const column = Array.from(end[1]).reduce((n, letter) => n * 26 + letter.charCodeAt(0) - 64, 0);
  if (column <= table.columns) return shape;
}

function bound(file: DocumentTables, reply: Bound) {
  return reply.kind === "wordTable" && file.context === reply.context && reply.review === file.review
    && file.expiresAtMs === reply.expiresAtMs && current(reply.expiresAtMs);
}

function target(file: DocumentTables, choice: TableReview, index: number, range: string) {
  const table = file.tables[index - 1];
  const area = wordArea(range, table);
  if (!table || !area || !fields(choice, 9) || !bound(file, choice) || !uuid(choice.decision)
    || choice.decision === file.context || choice.decision === file.review || !matches(choice.table, table)
    || choice.range !== range || choice.width !== area.width || choice.height !== area.height) throw new Error();
  return area;
}

export async function chooseDocument(owner: Owner) {
  const reply = await request<DocumentTables & { cancelled?: true }>(owner, { type: "choose" });
  if (fields(reply, 3) && reply.cancelled === true) return null;
  if (!valid(owner, reply)) throw new Error();
  return reply as DocumentTables;
}

export async function clearDocument(owner: Owner, review?: string) {
  if (review !== undefined && !uuid(review)) throw new Error();
  const result = await request<{ cleared: true }>(owner, review ? { type: "clear", review } : { type: "clear" });
  if (!fields(result, 3) || result.cleared !== true) throw new Error();
}

export async function reviewTable(owner: Owner, file: DocumentTables, table: number, range: string) {
  if (!valid(owner, file) || !Number.isInteger(table) || !wordArea(range, file.tables[table - 1])) throw new Error();
  const result = await request<TableReview>(owner, { type: "reviewTable", table, review: file.review, range });
  target(file, result, table, range);
  return result;
}

export async function checkDocument(owner: Owner, file: DocumentTables, choice?: TableReview, shown = false) {
  if (!valid(owner, file)) throw new Error();
  if (choice) target(file, choice, choice.table.index, choice.range);
  const reply = await request<Bound & { decision: string | null; visible: boolean }>(owner, { type: "check", review: file.review });
  if (!fields(reply, 6) || !bound(file, reply) || reply.decision !== (choice?.decision ?? null)
    || reply.visible !== shown) throw new Error();
}

export function wordLiterals(cells: Cell[], addresses: string[]) {
  const result = checkedCells(cells, addresses);
  let previous = "";
  for (const cell of result) {
    if (cell.kind !== "blank" && cell.kind !== "text" || /[\\/:|%\x60\uff01-\uff5e]/u.test(cell.value)) throw new Error();
    const plain = cell.value.normalize("NFKC").replace(/\s/gu, "");
    if (plain) {
      // Keep the neighboring-cell boundary used by the native broker.
      const joined = previous + plain;
      if (!safeWorkbookText(plain) || !safeWorkbookSequence(joined)) throw new Error();
      previous = plain;
    }
  }
  return result;
}

export async function readTable(owner: Owner, file: DocumentTables, choice: TableReview, signal: AbortSignal) {
  if (signal.aborted || !valid(owner, file)) throw new Error();
  const { table, range, review, decision } = choice;
  const area = target(file, choice, table.index, range);
  const status = await request<Bound & { decision: string; ready: true }>(owner, {
    type: "read", review, decision, confirmed: true, privateOnly: true,
  });
  if (signal.aborted || !fields(status, 6) || !bound(file, status) || status.decision !== decision || status.ready !== true) throw new Error();
  const reply = await request<Bound & { decision: string; table: WordTable; range: string; cells: Cell[] }>(
    owner, { type: "reveal", review, decision },
  );
  if (signal.aborted || !fields(reply, 8) || !bound(file, reply) || reply.decision !== decision
    || !matches(reply.table, table) || reply.range !== range) throw new Error();
  const cells = wordLiterals(reply.cells, area.addresses);
  await checkDocument(owner, file, choice, true);
  if (signal.aborted || !current(file.expiresAtMs)) throw new Error();
  return cells;
}
