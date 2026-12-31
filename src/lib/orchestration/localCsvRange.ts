// CSV is an owner-only file capability. No JavaScript path, header inference,
// delimiter override or public session identifier reaches the broker.
import { invoke } from "@tauri-apps/api/core";
import {
  parseArea, safeWorkbookSequence, safeWorkbookText, type Cell, type Command, type Owner,
} from "./localWorkbook";
import { fields, time, uuid } from "./workerOperation";

export const csvCapability = "viewer.ownerCsvRange";
interface Bound { context: string; kind: "csv"; review: string; expiresAtMs: number }
export interface CsvLayout { rows: number; columns: number; bom: boolean; endings: "lf" | "crlf" | "none"; maxLines?: 2 | 3 | 4 }
export interface CsvFile extends Bound { name: string; bytes: number; digest: string; layout: CsvLayout }
export interface CsvReview extends Bound {
  decision: string;
  layout: CsvLayout;
  range: string;
  width: number;
  height: number;
}
type CsvCommand = Exclude<Command, { type: "review" }> | { type: "reviewCsv"; review: string; range: string };
export type CsvRequest = Owner & { command: CsvCommand; kind: "csv" };

async function request<T>(owner: Owner, command: CsvCommand) {
  const { generation, subscriptionId, context } = owner;
  if (!generation || !subscriptionId || subscriptionId.length > 128 || !uuid(context)) throw new Error();
  const request: CsvRequest = { generation, subscriptionId, context, command, kind: "csv" };
  const reply = await invoke<T & { kind: "csv"; context: string }>("orchestration_local_workbook", { request });
  if (reply?.kind !== "csv" || reply.context !== context) throw new Error();
  return reply;
}

function current(ms: number) {
  const now = Date.now();
  return time(ms) && ms > now && ms <= now + 120000;
}

function shape(grid: CsvLayout) {
  const multiline = !!grid && Object.hasOwn(grid, "maxLines");
  return fields(grid, multiline ? 5 : 4) && typeof grid.bom === "boolean"
    && (!multiline || (grid.endings !== "none" && (grid.maxLines === 2 || grid.maxLines === 3 || grid.maxLines === 4)))
    && Number.isInteger(grid.rows) && grid.rows >= 1 && grid.rows <= 4096
    && Number.isInteger(grid.columns) && grid.columns >= 2 && grid.columns <= 64
    && grid.rows * grid.columns <= 131072
    && (grid.endings === "lf" || grid.endings === "crlf" || (grid.rows === 1 && grid.endings === "none"));
}

function same(grid: CsvLayout, expected: CsvLayout) {
  return shape(grid) && grid.rows === expected.rows && grid.columns === expected.columns
    && grid.bom === expected.bom && grid.endings === expected.endings && grid.maxLines === expected.maxLines;
}

const encoder = new TextEncoder();
function valid(owner: Owner, file: CsvFile) {
  if (!fields(file, 8) || file.kind !== "csv" || owner.context !== file.context
    || !uuid(file.review) || file.review === file.context || !current(file.expiresAtMs)
    || !safeWorkbookText(file.name) || !/\.csv$/i.test(file.name) || encoder.encode(file.name).length > 160
    || /^[. ]|^~\$|[\\/?:*"|]/.test(file.name) || !Number.isSafeInteger(file.bytes) || file.bytes > 524288
    || typeof file.digest !== "string" || !/^[0-9a-f]{64}$/.test(file.digest) || !shape(file.layout)) return false;
  const { rows, columns, endings, bom } = file.layout;
  const breaks = endings === "none" ? 0 : Math.max(rows - 1, 1) * (endings === "lf" ? 1 : 2);
  return file.bytes >= rows * (columns - 1) + breaks + (bom ? 3 : 0);
}

export function csvArea(value: string, layout: CsvLayout) {
  const area = parseArea(value);
  if (!area || !shape(layout)) return;
  const end = /^([A-Z]{1,2})([1-9]\d{0,3})$/.exec(area.addresses[area.addresses.length - 1]);
  if (!end || Number(end[2]) > layout.rows) return;
  const column = Array.from(end[1]).reduce((n, char) => n * 26 + char.charCodeAt(0) - 64, 0);
  if (column <= layout.columns) return area;
}

function bound(file: CsvFile, reply: Bound) {
  return reply.kind === "csv" && reply.context === file.context && reply.review === file.review
    && reply.expiresAtMs === file.expiresAtMs && current(reply.expiresAtMs);
}

function target(file: CsvFile, choice: CsvReview, range: string) {
  const area = csvArea(range, file.layout);
  if (!area || !fields(choice, 9) || !bound(file, choice) || !uuid(choice.decision)
    || choice.decision === file.review || choice.decision === file.context || !same(choice.layout, file.layout)
    || choice.range !== range || choice.width !== area.width || choice.height !== area.height) throw new Error();
  return area;
}

export async function chooseCsv(owner: Owner) {
  const reply = await request<CsvFile & { cancelled?: true }>(owner, { type: "choose" });
  if (fields(reply, 3) && reply.cancelled === true) return null;
  if (!valid(owner, reply)) throw new Error();
  return reply as CsvFile;
}

export async function clearCsv(owner: Owner, review?: string) {
  if (review !== undefined && !uuid(review)) throw new Error();
  const result = await request<{ cleared: true }>(owner, review ? { type: "clear", review } : { type: "clear" });
  if (!fields(result, 3) || result.cleared !== true) throw new Error();
}

export async function reviewCsv(owner: Owner, file: CsvFile, index: number, range: string) {
  if (!valid(owner, file) || index !== 1 || !csvArea(range, file.layout)) throw new Error();
  const result = await request<CsvReview>(owner, { type: "reviewCsv", review: file.review, range });
  target(file, result, range);
  return result;
}

export async function checkCsv(owner: Owner, file: CsvFile, choice?: CsvReview, visible = false) {
  if (!valid(owner, file) || (!choice && visible)) throw new Error();
  if (choice) target(file, choice, choice.range);
  const result = await request<Bound & { decision: string | null; visible: boolean }>(
    owner, { type: "check", review: file.review },
  );
  if (!fields(result, 6) || !bound(file, result) || result.decision !== (choice?.decision ?? null)
    || result.visible !== visible) throw new Error();
}

// Empty fields are real cells. Never coerce numbers, discard leading zeroes,
// build links, accept markup, or render unverified partial results.
export function csvLiterals(cells: Cell[], addresses: string[], maxLines = 1) {
  if (!Array.isArray(cells) || !addresses.length || addresses.length > 160 || cells.length !== addresses.length
    || !Number.isInteger(maxLines) || maxLines < 1 || maxLines > 4) throw new Error();
  let total = 0;
  let previous = "";
  let joined = "";
  for (const [i, cell] of cells.entries()) {
    if (!fields(cell, 3) || cell.address !== addresses[i] || typeof cell.value !== "string"
      || cell.value.length > 256 || !safeWorkbookText(cell.value.replaceAll("\n", " "))) throw new Error();
    if (cell.value === "" && cell.kind === "blank") continue;
    const lines = cell.value.split("\n");
    if (cell.kind !== "text" || lines.length > maxLines) throw new Error();
    for (const line of lines) {
      if (!line.trim() || line.trimStart().startsWith("-") || !safeWorkbookText(line)
        || !/^(?:[a-zA-Z0-9\u4e00-\u9fff _,"'()-]+| *[0-9]+\.[0-9]+ *)$/u.test(line)) throw new Error();
    }
    total += encoder.encode(cell.value).length;
    const flat = cell.value.replace(/[ \n]/g, "");
    if (total > 16384 || !safeWorkbookText(flat) || !safeWorkbookSequence(previous + flat)) throw new Error();
    previous = flat;
    joined += flat.replace(/[-_]/g, "");
  }
  if (/(?:api|access|private)key|pass(?:word|code|phrase)|credential|token|bearer|secret|密码|验证码|口令|密钥|令牌|[0-9]{8}/i.test(joined)) {
    throw new Error();
  }
  return cells;
}

export async function readCsv(owner: Owner, file: CsvFile, choice: CsvReview, signal: AbortSignal) {
  if (signal.aborted || !valid(owner, file)) throw new Error();
  const { range, review, decision } = choice;
  const area = target(file, choice, range);
  const status = await request<Bound & { decision: string; ready: true }>(owner, {
    type: "read", review, decision, confirmed: true, privateOnly: true,
  });
  if (signal.aborted || !fields(status, 6) || !bound(file, status)
    || status.decision !== decision || status.ready !== true) throw new Error();
  const result = await request<Bound & { decision: string; layout: CsvLayout; range: string; cells: Cell[] }>(
    owner, { type: "reveal", review, decision },
  );
  if (signal.aborted || !fields(result, 8) || !bound(file, result) || result.decision !== decision
    || !same(result.layout, file.layout) || result.range !== range) throw new Error();
  const cells = csvLiterals(result.cells, area.addresses, file.layout.maxLines);
  await checkCsv(owner, file, choice, true);
  if (signal.aborted) throw new Error();
  return cells;
}
