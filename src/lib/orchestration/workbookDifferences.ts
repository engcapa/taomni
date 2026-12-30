// Independent Linux Worker comparison. Source names and both typed grids
// stay in the owner's review. No private reader or single-range ticket fits.
import { invoke } from "@tauri-apps/api/core";
import { readDatabaseHistory } from "./databaseSession";
import { checkedCells, workbookDetails, type Cell, type Sheet, type WorkbookDetails } from "./localWorkbook";
import { publicArea, receiptStates, type Audience, type Chosen, type WorkbookRecord } from "./publicWorkbook";
import { fields, time, uuid, type OperationBinding } from "./workerOperation";

const endpoint = "orchestration_workbook_session";
const encoder = new TextEncoder();
const purpose = "differences";
type Change = "same" | "added" | "removed" | "typeChanged" | "valueChanged";
export type Difference = { address: string; change: Change };
export interface Comparison extends Chosen {
  agentId: string;
  runId: string;
  proposal: string;
  baseline: Sheet;
  candidate: Sheet;
  range: string;
  before: Cell[];
  after: Cell[];
  differences: Difference[];
}

export interface Acknowledgements {
  baseline: boolean;
  candidate: boolean;
  differences: boolean;
}

type Envelope = OperationBinding & {
  purpose: string;
  status: string;
  context: string;
  subscriptionId: string;
};
type Command = { type: string; [key: string]: unknown };

async function send<T>(b: Audience, command: Command, extra: number) {
  const { generation, taskId, dispatchId, subscriptionId, context } = b;
  if (!generation || !subscriptionId || !taskId || !uuid(context)
    || (!dispatchId && command.type !== "history")) throw new Error();
  const reply = await invoke<T & Envelope>(endpoint, {
    request: { generation, taskId, dispatchId, subscriptionId, context, purpose, command },
  });
  const count = command.type === "choose" && reply?.status === "cancelled" ? 0 : extra;
  if (!fields(reply, 7 + count) || reply.purpose !== purpose || reply.context !== context
    || reply.subscriptionId !== subscriptionId || reply.generation !== generation
    || reply.taskId !== taskId || reply.dispatchId !== dispatchId) throw new Error();
  return reply;
}

function current(expires: number, seconds: number) {
  const now = Date.now();
  return time(expires) && expires > now && expires <= now + seconds * 1000;
}

function selected(b: Audience, file: Chosen) {
  return !!b.dispatchId && uuid(file.review) && b.context === file.context && current(file.expiresAtMs, 120)
    && fields(file.file, 4) && workbookDetails(file.file) && file.file.sheets.length >= 2;
}

function sameFile(a: WorkbookDetails, b: WorkbookDetails) {
  return a.digest === b.digest && a.bytes === b.bytes && a.name === b.name && a.sheets.length === b.sheets.length
    && a.sheets.every((s, i) => s.index === b.sheets[i].index && s.name === b.sheets[i].name);
}

function pair(choice: Chosen, baseline: number, candidate: number) {
  return baseline !== candidate && [baseline, candidate].every((index) =>
    Number.isInteger(index) && choice.file.sheets[index - 1]?.index === index);
}

function grid(list: Cell[], addresses: string[]) {
  let size = 0;
  for (const cell of checkedCells(list, addresses)) {
    size += encoder.encode(cell.value).length;
    if (size > 4096 || /[\\/:|%\x60\u3008\u3009\uff01-\uff5e]/.test(cell.value)) throw new Error();
  }
}

function privacy(cells: Cell[]) {
  let previous = "";
  for (const { value } of cells) {
    if (value === "") continue;
    const joined = (previous.trimEnd() + value.trimStart()).normalize("NFKC");
    if (/(?:www\.|(?:api|private|access)[ _-]?key|bearer|token|secret|credential|pass(?:word|code|phrase)|密码|口令|验证码|密钥|令牌)/i.test(joined)
      || /[a-z0-9_+=/-]{24}/i.test(joined) || /\p{N}{8}/u.test(joined)) throw new Error();
    previous = value;
  }
}

function difference(a: Cell, b: Cell): Change {
  if (a.kind === "blank") return b.kind === "blank" ? "same" : "added";
  if (b.kind === "blank") return "removed";
  if (a.kind !== b.kind) return "typeChanged";
  return a.value === b.value ? "same" : "valueChanged";
}

function verify(b: Audience, choice: Chosen, offer: Comparison, baseline: number, candidate: number, range: string) {
  const area = publicArea(range);
  if (!area || !selected(b, choice) || !selected(b, offer) || !sameFile(choice.file, offer.file)
    || b.agentId !== offer.agentId || b.runId !== offer.runId || offer.review !== choice.review
    || !uuid(offer.proposal) || offer.proposal === choice.review || !current(offer.expiresAtMs, 60)
    || offer.expiresAtMs > choice.expiresAtMs || !pair(choice, baseline, candidate) || offer.range !== range
    || !fields(offer.baseline, 2) || offer.baseline.index !== baseline || offer.baseline.name !== choice.file.sheets[baseline - 1].name
    || !fields(offer.candidate, 2) || offer.candidate.index !== candidate || offer.candidate.name !== choice.file.sheets[candidate - 1].name
    || !Array.isArray(offer.differences) || offer.differences.length !== area.addresses.length) throw new Error();
  grid(offer.before, area.addresses);
  grid(offer.after, area.addresses);
  privacy(offer.before);
  privacy(offer.after);
  privacy(offer.before.flatMap((cell, index) => [cell, offer.after[index]]));
  for (const [index, item] of offer.differences.entries()) {
    if (!fields(item, 2) || item.address !== area.addresses[index]
      || item.change !== difference(offer.before[index], offer.after[index])) throw new Error();
  }
}

export async function chooseComparison(b: Audience): Promise<Chosen | null> {
  const reply = await send<Chosen>(b, { type: "choose" }, 3);
  if (reply.status === "cancelled") return null;
  if (reply.status !== "chosen" || !selected(b, reply)) throw new Error();
  return { context: b.context, review: reply.review, file: reply.file, expiresAtMs: reply.expiresAtMs };
}

export async function compareSheets(b: Audience, file: Chosen, baseline: number, candidate: number, range: string) {
  if (!selected(b, file) || !publicArea(range) || !pair(file, baseline, candidate)) throw new Error();
  const reply = await send<Comparison>(b, { type: "compare", review: file.review, baseline, candidate, range }, 12);
  if (reply.status !== "comparison") throw new Error();
  verify(b, file, reply, baseline, candidate, range);
  return reply;
}

export async function checkComparison(b: Audience, file: Chosen, offer?: Comparison) {
  if (!selected(b, file)) throw new Error();
  if (offer) verify(b, file, offer, offer.baseline.index, offer.candidate.index, offer.range);
  const { review } = file;
  const proposal = offer?.proposal ?? null;
  const reply = await send<{ review: string; proposal: string | null; expiresAtMs: number }>(
    b, { type: "check", review, proposal }, 3,
  );
  if (reply.status !== "current" || reply.review !== review || reply.proposal !== proposal
    || reply.expiresAtMs !== (offer ?? file).expiresAtMs || !current(reply.expiresAtMs, offer ? 60 : 120)) throw new Error();
}

export async function comparisonDigest(b: Audience, offer: Comparison) {
  const { file, baseline, candidate, range, before, after, differences } = offer;
  const bytes = encoder.encode(JSON.stringify([
    "public-workbook-differences-v1",
    [b.generation, offer.runId, b.taskId, b.dispatchId, offer.agentId, b.subscriptionId, offer.context,
      offer.review, offer.proposal, offer.expiresAtMs],
    [file.name, file.digest, file.bytes], [baseline.index, baseline.name], [candidate.index, candidate.name], range,
    differences.map((item, i) => [item.address, before[i].kind, before[i].value, after[i].kind, after[i].value, item.change]),
  ]));
  try {
    const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
    return Array.from(digest, (byte) => byte.toString(16).padStart(2, "0")).join("");
  } finally {
    bytes.fill(0);
  }
}

export async function approveComparison(
  b: Audience, choice: Chosen, offer: Comparison, consent: Acknowledgements, live: () => boolean,
) {
  if (consent.baseline !== true || consent.candidate !== true || consent.differences !== true || !live()) throw new Error();
  verify(b, choice, offer, offer.baseline.index, offer.candidate.index, offer.range);
  const { proposal, review, expiresAtMs } = offer;
  const projectionDigest = await comparisonDigest(b, offer);
  if (!live() || !current(expiresAtMs, 60)) throw new Error();
  const reply = await send<{ operationId: string; proposal: string; review: string; expiresAtMs: number }>(b, {
    type: "startComparison", proposal, review, projectionDigest, confirmed: true,
    acknowledgeBaseline: true, acknowledgeCandidate: true, acknowledgeDifferences: true,
  }, 4);
  if (reply.status !== "started" || reply.review !== review || reply.proposal !== proposal || !uuid(reply.operationId)
    || !current(reply.expiresAtMs, 60) || reply.expiresAtMs > expiresAtMs) throw new Error();
  return reply.operationId;
}

export async function dismissComparison(b: Audience, review?: string) {
  if (review !== undefined && !uuid(review)) throw new Error();
  const reply = await send<{ review: string | null }>(b, review ? { type: "dismiss", review } : { type: "dismiss" }, 1);
  if (reply.status !== "dismissed" || reply.review !== (review ?? null)) throw new Error();
}

export async function comparisonHistory(b: Audience) {
  const rows = await readDatabaseHistory(b, async <T>(_binding: OperationBinding, command: Command, count: number) => {
    if (command.type !== "history" || count !== 2) throw new Error();
    return send<T>(b, command, 1);
  });
  if (!rows.every((item): item is WorkbookRecord => Object.hasOwn(receiptStates, item.state)
    && item.updatedAtMs >= item.startedAtMs && item.expiresAtMs - item.startedAtMs <= 60000
    && (item.state !== "ready" || item.updatedAtMs < item.expiresAtMs))) throw new Error();
  return rows;
}

export async function revokeComparison(b: Audience, operationId: string) {
  if (!uuid(operationId)) throw new Error();
  const reply = await send<{ operationId: string }>(b, { type: "cancel", operationId }, 1);
  if (reply.operationId !== operationId || (reply.status !== "revoked" && reply.status !== "cancelling")) throw new Error();
  return reply.status;
}
