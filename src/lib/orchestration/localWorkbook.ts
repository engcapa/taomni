// The picker owns the absolute path and file. Only an opaque decision may
// release the exact rectangular projection to this renderer once.
import { invoke } from "@tauri-apps/api/core";
import { fields, time, uuid } from "./workerOperation";

export interface Owner {
  generation: string;
  subscriptionId: string;
  context: string;
}

interface Bound { context: string; review: string; expiresAtMs: number }
export interface Sheet { index: number; name: string }
export interface Workbook extends Bound { name: string; digest: string; bytes: number; sheets: Sheet[] }
interface Area { width: number; height: number; addresses: string[] }
export interface Review extends Bound { decision: string; sheet: Sheet; range: string; width: number; height: number }
export interface Cell { address: string; kind: "text" | "number" | "boolean" | "blank"; value: string }

export type Command =
  | { type: "choose" }
  | { type: "review"; review: string; sheet: number; range: string }
  | { type: "read"; review: string; decision: string; confirmed: true; privateOnly: true }
  | { type: "reveal"; review: string; decision: string }
  | { type: "check"; review: string }
  | { type: "clear"; review?: string };

function request<T>(owner: Owner, command: Command) {
  const { generation, subscriptionId, context } = owner;
  if (!generation || !subscriptionId || !uuid(context)) throw new Error();
  return invoke<T>("orchestration_local_workbook", { request: { generation, subscriptionId, context, command } });
}

function coordinate(value: string) {
  const hit = /^([A-Z]{1,3})([1-9][0-9]{0,6})$/.exec(value);
  if (!hit || hit[0] !== value) return;
  const col = Array.from(hit[1]).reduce((total, char) => total * 26 + char.charCodeAt(0) - 64, 0);
  const row = Number(hit[2]);
  if (col <= 16384 && row <= 1048576) return { col, row };
}

function column(n: number) {
  let label = "";
  while (n) {
    n -= 1;
    label = String.fromCharCode(n % 26 + 65) + label;
    n = Math.floor(n / 26);
  }
  return label;
}

export function parseArea(value: string): Area | undefined {
  if (typeof value !== "string" || value.length > 21) return;
  const parts = value.split(":");
  if (parts.length > 2 || parts[0] === parts[1]) return;
  const start = coordinate(parts[0]);
  const end = parts.length === 1 ? start : coordinate(parts[1]);
  if (!start || !end) return;
  const width = end.col - start.col + 1;
  const height = end.row - start.row + 1;
  if (width < 1 || width > 8 || height < 1 || height > 20) return;
  const addresses: string[] = [];
  for (let i = start.row; i <= end.row; ++i) {
    for (let j = start.col; j <= end.col; ++j) addresses.push(column(j) + i);
  }
  return { width, height, addresses };
}

const encoder = new TextEncoder();
function safe(value: string) {
  if (typeof value !== "string" || encoder.encode(value).length > 256) return false;
  return safeWorkbookSequence(value);
}

export function safeWorkbookSequence(value: string) {
  const text = value.normalize("NFKC");
  return !/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}@<>]/u.test(text)
    && !/(?:www\.|:\/\/|api[ _-]?key|bearer|token|secret|credential|(?:private|access)[ _-]?key|pass(?:word|code|phrase)|密码|口令|验证码|密钥|令牌)/i.test(text)
    && !/[a-z0-9_+=/-]{24}|_x[0-9a-f]{4}_/i.test(text) && !/\p{N}{8}/u.test(text);
}

function current(expires: number) {
  const now = Date.now();
  return time(expires) && expires > now && expires <= now + 120000;
}

function visible(sheet: Sheet, index: number) {
  return fields(sheet, 2) && sheet.index === index && safe(sheet.name) && sheet.name.length > 0
    && sheet.name.length <= 31 && sheet.name.trim() === sheet.name && !/[\\/:?*[\]]/.test(sheet.name);
}

function valid(owner: Owner, file: Workbook) {
  if (!fields(file, 7) || owner.context !== file.context || !uuid(file.review) || !current(file.expiresAtMs)) return false;
  return workbookDetails(file);
}

export type WorkbookDetails = Pick<Workbook, "name" | "digest" | "bytes" | "sheets">;

export function workbookDetails(file: WorkbookDetails) {
  if (!safe(file.name) || !/\.xlsx$/i.test(file.name) || encoder.encode(file.name).length > 160
    || /^[. ]|^~\$|[\\/?:*"|]/.test(file.name) || !Number.isSafeInteger(file.bytes)
    || file.bytes <= 0 || file.bytes > 4194304 || typeof file.digest !== "string" || !/^[0-9a-f]{64}$/.test(file.digest)) return false;
  const sheets = file.sheets;
  return Array.isArray(sheets) && sheets.length > 0 && sheets.length <= 10 && sheets.every((s, i) => visible(s, i + 1))
    && new Set(sheets.map((s) => s.name.toLowerCase())).size === sheets.length;
}

function bound(item: Workbook, reply: Bound) {
  return reply.context === item.context && reply.review === item.review
    && reply.expiresAtMs === item.expiresAtMs && current(reply.expiresAtMs);
}

function verify(item: Workbook, receipt: Review, sheet: number, range: string) {
  const area = parseArea(range);
  if (!area || !fields(receipt, 8) || !bound(item, receipt) || !uuid(receipt.decision)
    || !visible(receipt.sheet, sheet) || receipt.sheet.name !== item.sheets[sheet - 1]?.name
    || receipt.range !== range || receipt.width !== area.width || receipt.height !== area.height) throw new Error();
  return area;
}

export async function chooseWorkbook(owner: Owner) {
  const file = await request<Workbook & { cancelled?: true }>(owner, { type: "choose" });
  if (fields(file, 2) && file.context === owner.context && file.cancelled === true) return null;
  if (!valid(owner, file)) throw new Error();
  return file as Workbook;
}

export async function clearWorkbook(owner: Owner, review?: string) {
  const result = await request<{ context: string; cleared: true }>(owner, review ? { type: "clear", review } : { type: "clear" });
  if (!fields(result, 2) || result.context !== owner.context || result.cleared !== true) throw new Error();
}

export async function reviewWorkbook(owner: Owner, file: Workbook, sheet: number, range: string) {
  if (!valid(owner, file) || !Number.isInteger(sheet) || !file.sheets[sheet - 1] || !parseArea(range)) throw new Error();
  const result = await request<Review>(owner, { type: "review", review: file.review, sheet, range });
  verify(file, result, sheet, range);
  return result;
}

export async function checkWorkbook(owner: Owner, file: Workbook, review?: Review, shown = false) {
  if (!valid(owner, file)) throw new Error();
  if (review) verify(file, review, review.sheet.index, review.range);
  const result = await request<Bound & { decision: string | null; visible: boolean }>(owner, { type: "check", review: file.review });
  if (!fields(result, 5) || !bound(file, result) || result.decision !== (review?.decision ?? null) || result.visible !== shown) throw new Error();
}

export function checkedCells(values: Cell[], addresses: string[]) {
  if (!Array.isArray(values) || values.length !== addresses.length) throw new Error();
  let size = 0;
  for (const [index, cell] of values.entries()) {
    if (!fields(cell, 3) || cell.address !== addresses[index] || !safe(cell.value)) throw new Error();
    if (!(cell.kind === "blank" && cell.value === ""
      || cell.kind === "text" && cell.value.trim() && !/^[=+@-]/.test(cell.value.normalize("NFKC").trimStart())
      || cell.kind === "boolean" && (cell.value === "true" || cell.value === "false")
      || cell.kind === "number" && /^-?(0|[1-9][0-9]*)(\.[0-9]+)?$/.test(cell.value)
        && cell.value.replace(/\D/g, "").length <= 15)) throw new Error();
    size += encoder.encode(cell.value).length;
  }
  if (!size || size > 16384) throw new Error();
  return values;
}

export async function readWorkbook(owner: Owner, file: Workbook, receipt: Review, signal: AbortSignal) {
  if (signal.aborted || !valid(owner, file)) throw new Error();
  const { sheet, range, review, decision } = receipt;
  const area = verify(file, receipt, sheet.index, range);
  const status = await request<Bound & { decision: string; ready: true }>(owner, {
    type: "read", review, decision, confirmed: true, privateOnly: true,
  });
  if (signal.aborted || !fields(status, 5) || !bound(file, status) || status.decision !== decision || status.ready !== true) throw new Error();
  const reply = await request<Bound & { decision: string; sheet: Sheet; range: string; cells: Cell[] }>(
    owner, { type: "reveal", review, decision },
  );
  if (signal.aborted || !fields(reply, 7) || !bound(file, reply) || reply.decision !== decision
    || !visible(reply.sheet, sheet.index) || reply.sheet.name !== sheet.name || reply.range !== range) throw new Error();
  const cells = checkedCells(reply.cells, area.addresses);
  await checkWorkbook(owner, file, receipt, true);
  if (signal.aborted) throw new Error();
  return cells;
}

// A shared display boundary for the two private file protocols.
export { safe as safeWorkbookText };
