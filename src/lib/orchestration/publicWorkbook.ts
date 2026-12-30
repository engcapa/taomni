// The only shared pieces of the private workbook path are pure shape,
// address and value checks. This task has its own desktop invocation.
import { invoke } from "@tauri-apps/api/core";
import { liveRecord, readDatabaseHistory, type DatabaseRecord } from "./databaseSession";
import { fields, operationApi, time, uuid, type OperationBinding } from "./workerOperation";
import { checkedCells, parseArea, workbookDetails, type Cell, type Sheet, type WorkbookDetails } from "./localWorkbook";

const endpoint = "orchestration_workbook_session";
const api = operationApi(endpoint);
const encoder = new TextEncoder();
export interface Audience extends OperationBinding {
  subscriptionId: string;
  context: string;
  agentId: string;
  runId: string;
}
export interface Chosen {
  context: string;
  review: string;
  expiresAtMs: number;
  file: WorkbookDetails;
}
export interface Proposal extends Chosen {
  agentId: string;
  runId: string;
  proposal: string;
  sheet: Sheet;
  range: string;
  cells: Cell[];
}
export const receiptStates = {
  reading: "orchestration.publicCellsReading",
  ready: "orchestration.publicCellsReady",
  consumed: "orchestration.publicCellsClaimed",
  cancelling: "orchestration.publicCellsStopping",
  cancelled: "orchestration.publicCellsStopped",
  revoked: "orchestration.dbRevoked",
  expired: "orchestration.dbExpired",
  interrupted: "orchestration.publicCellsInterrupted",
  failed: "orchestration.publicCellsFailed",
} as const;

export type WorkbookRecord = DatabaseRecord & { state: keyof typeof receiptStates };
export const unclaimed = liveRecord;

function wire(b: Audience) {
  const { generation, taskId, dispatchId, subscriptionId, context } = b;
  if (!uuid(context) || !generation || !taskId || !subscriptionId) throw new Error();
  return { context, generation, taskId, dispatchId, subscriptionId };
}

function current(expires: number, seconds: number) {
  const now = Date.now();
  return time(expires) && expires > now && expires <= now + seconds * 1000;
}

function selected(b: Audience, file: Chosen) {
  return !!b.dispatchId && uuid(file.review) && b.context === file.context && current(file.expiresAtMs, 120)
    && fields(file.file, 4) && workbookDetails(file.file);
}

export function publicArea(text: string) {
  const area = parseArea(text);
  return area && area.height <= 8 ? area : undefined;
}

function sameFile(a: WorkbookDetails, b: WorkbookDetails) {
  return a.digest === b.digest && a.bytes === b.bytes && a.name === b.name && a.sheets.length === b.sheets.length
    && a.sheets.every((s, i) => s.index === b.sheets[i].index && s.name === b.sheets[i].name);
}

function verify(b: Audience, choice: Chosen, offer: Proposal, sheet: number, range: string) {
  const area = publicArea(range);
  if (!area || !selected(b, choice) || !selected(b, offer) || !sameFile(choice.file, offer.file)
    || b.agentId !== offer.agentId || b.runId !== offer.runId || offer.review !== choice.review
    || !uuid(offer.proposal) || offer.proposal === choice.review || !current(offer.expiresAtMs, 60)
    || offer.expiresAtMs > choice.expiresAtMs || !fields(offer.sheet, 2) || offer.sheet.index !== sheet
    || !Number.isInteger(sheet) || offer.sheet.name !== choice.file.sheets[sheet - 1]?.name || offer.range !== range) throw new Error();
  const cells = checkedCells(offer.cells, area.addresses);
  let size = 0;
  for (const cell of cells) {
    size += encoder.encode(cell.value).length;
    if (size > 4096 || /[\\/:|%\x60\u3008\u3009\uff01-\uff5e]/.test(cell.value)) throw new Error();
  }
}

export async function publicChoose(b: Audience): Promise<Chosen | null> {
  if (!b.dispatchId) throw new Error();
  const reply = await invoke<Chosen & OperationBinding & { status: string }>(endpoint, {
    request: { ...wire(b), command: { type: "choose" } },
  });
  if (!reply || reply.generation !== b.generation || reply.taskId !== b.taskId
    || reply.dispatchId !== b.dispatchId || reply.context !== b.context) throw new Error();
  if (fields(reply, 5) && reply.status === "cancelled") return null;
  if (!fields(reply, 8) || reply.status !== "chosen" || !selected(b, reply)) throw new Error();
  return { review: reply.review, context: reply.context, file: reply.file, expiresAtMs: reply.expiresAtMs };
}

export async function publicPreview(b: Audience, file: Chosen, sheet: number, range: string): Promise<Proposal> {
  if (!selected(b, file) || !publicArea(range) || !Number.isInteger(sheet) || !file.file.sheets[sheet - 1]) throw new Error();
  const reply = await api.request<Proposal & { status: string }>(wire(b),
    { type: "review", review: file.review, sheet, range }, 11);
  if (reply.status !== "review") throw new Error();
  verify(b, file, reply, sheet, range);
  return reply;
}

export async function publicCheck(b: Audience, item: Chosen, offer?: Proposal) {
  if (!selected(b, item)) throw new Error();
  if (offer) verify(b, item, offer, offer.sheet.index, offer.range);
  const { review } = item;
  const proposal = offer?.proposal ?? null;
  const reply = await api.request<Chosen & { status: string; proposal: string | null }>(wire(b),
    { type: "check", review, proposal }, 5);
  if (reply.status !== "current" || reply.review !== review || reply.context !== b.context
    || reply.proposal !== proposal || reply.expiresAtMs !== (offer ?? item).expiresAtMs
    || !current(reply.expiresAtMs, offer ? 60 : 120)) throw new Error();
}

export async function workbookConsentDigest(b: OperationBinding, offer: Proposal) {
  const wire = JSON.stringify([
    "public-workbook-review-v1", b.generation, offer.runId, b.taskId, b.dispatchId, offer.agentId, offer.context,
    offer.review, offer.proposal, offer.file.name, offer.file.digest, offer.file.bytes, offer.sheet.index, offer.sheet.name,
    offer.range, offer.cells.map((c) => [c.address, c.kind, c.value]),
  ]);
  const bytes = new Uint8Array(await crypto.subtle.digest("SHA-256", encoder.encode(wire)));
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

export async function publicStart(
  b: Audience, choice: Chosen, offer: Proposal, consent: boolean, live: () => boolean,
) {
  if (!consent) throw new Error();
  verify(b, choice, offer, offer.sheet.index, offer.range);
  const projectionDigest = await workbookConsentDigest(b, offer);
  if (!live() || !current(offer.expiresAtMs, 60)) throw new Error();
  const { proposal, review } = offer;
  const reply = await api.request<{
    status: string; context: string; operationId: string; expiresAtMs: number; review: string; proposal: string;
  }>(wire(b), { type: "start", proposal, review, projectionDigest, confirmed: true, acknowledgePublicWorkbook: true }, 6);
  if (reply.status !== "started" || reply.review !== review || reply.proposal !== proposal || !uuid(reply.operationId)
    || reply.context !== b.context || !current(reply.expiresAtMs, 90) || reply.expiresAtMs > choice.expiresAtMs) throw new Error();
  return reply.operationId;
}

export async function publicDismiss(b: Audience, review?: string) {
  if (review !== undefined && !uuid(review)) throw new Error();
  const result = await invoke<{ status: string; context: string }>(endpoint, { request: {
    ...wire(b), command: review ? { type: "dismiss", review } : { type: "dismiss" },
  } });
  if (!fields(result, 2) || result.context !== b.context || result.status !== "dismissed") throw new Error();
}

export async function publicReceipts(b: Audience) {
  const rows = await readDatabaseHistory(wire(b), api.request);
  if (!rows.every((item): item is WorkbookRecord => Object.hasOwn(receiptStates, item.state)
    && item.updatedAtMs >= item.startedAtMs)) throw new Error();
  return rows;
}

export const publicRevoke = (b: Audience, id: string) => api.cancel(wire(b), id);
