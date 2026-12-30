// Only common shape checks come from the owner-private reader. All public
// selections belong to a separate Worker plan and native picker invocation.
import { wordArea, wordFileInfo, wordLiterals, type WordFile, type WordTable } from "./localWordTable";
import { safeWorkbookSequence, type Cell } from "./localWorkbook";
import { current, officeWorkerApi } from "./officeWorkerApi";
import type { Audience } from "./publicWorkbook";
import { fields, uuid } from "./workerOperation";

const { send, dismiss, history, revoke } = officeWorkerApi("publicWordTable");
export { dismiss as dismissWord, history as wordHistory, revoke as revokeWord };
const encoder = new TextEncoder();

export interface ChosenWord {
  review: string;
  context: string;
  expiresAtMs: number;
  file: WordFile;
}

export interface WordDisclosure extends ChosenWord {
  proposal: string;
  runId: string;
  agentId: string;
  table: WordTable;
  range: string;
  cells: Cell[];
}

export interface WordConsent { content: boolean; recipient: boolean }

export function publicWordArea(range: string, table: WordTable | undefined) {
  const area = wordArea(range, table);
  return area && area.height <= 8 ? area : undefined;
}

function sameTable(left: WordTable, right: WordTable) {
  return fields(left, 3) && left.index === right.index && left.rows === right.rows && left.columns === right.columns;
}

function sameFile(left: WordFile, right: WordFile) {
  return left.name === right.name && left.bytes === right.bytes && left.digest === right.digest
    && left.tables.length === right.tables.length && left.tables.every((t, i) => sameTable(t, right.tables[i]));
}

function original(b: Audience, chosen: ChosenWord) {
  return !!b.dispatchId && !!b.runId && !!b.agentId && chosen.context === b.context
    && uuid(chosen.review) && chosen.review !== b.context && current(chosen.expiresAtMs, 120)
    && fields(chosen.file, 4) && wordFileInfo(chosen.file);
}

function sequence(cells: Cell[]) {
  let previous = "";
  let compact = "";
  for (const { value } of cells) {
    if (/[〈〉]/u.test(value)) throw new Error();
    const plain = value.normalize("NFKC").replace(/\s/gu, "");
    if (!plain) continue;
    if (!safeWorkbookSequence(previous + plain)) throw new Error();
    previous = plain;
    compact += plain.replace(/[^\p{L}\p{N}]/gu, "");
  }
  if (/pass(?:word|code|phrase|wd)|bearer|token|secret|credential|(?:private|access|api)key|authorization|密钥|密码|验证码|令牌|口令|\p{N}{8}/iu.test(compact)) {
    throw new Error();
  }
}

function verify(b: Audience, choice: ChosenWord, view: WordDisclosure, index: number, range: string) {
  const table = choice.file.tables[index - 1];
  const area = publicWordArea(range, table);
  if (!Number.isInteger(index) || !area || !table || !original(b, choice) || !original(b, view)
    || !sameFile(choice.file, view.file) || view.agentId !== b.agentId || view.runId !== b.runId
    || view.review !== choice.review || !uuid(view.proposal) || view.proposal === b.context
    || view.proposal === view.review || !current(view.expiresAtMs, 60) || view.expiresAtMs > choice.expiresAtMs
    || !sameTable(view.table, table) || range !== view.range) throw new Error();
  const cells = wordLiterals(view.cells, area.addresses);
  if (cells.reduce((total, cell) => total + encoder.encode(cell.value).length, 0) > 4096) throw new Error();
  sequence(cells);
  for (let col = 0; col < area.width; col++) sequence(cells.filter((_, n) => n % area.width === col));
}

export async function chooseWord(b: Audience): Promise<ChosenWord | null> {
  const reply = await send<ChosenWord>(b, { type: "choose" }, 3);
  if (reply.status === "cancelled") return null;
  if (reply.status !== "chosen" || !original(b, reply)) throw new Error();
  return { review: reply.review, file: reply.file, context: reply.context, expiresAtMs: reply.expiresAtMs };
}

export async function reviewWord(b: Audience, choice: ChosenWord, table: number, range: string) {
  if (!original(b, choice) || !Number.isInteger(table) || !publicWordArea(range, choice.file.tables[table - 1])) throw new Error();
  const view = await send<WordDisclosure>(b, { type: "reviewPublicTable", review: choice.review, table, range }, 9);
  if (view.status !== "tableReview") throw new Error();
  verify(b, choice, view, table, range);
  return view;
}

export async function checkWord(b: Audience, choice: ChosenWord, view?: WordDisclosure) {
  if (!original(b, choice)) throw new Error();
  if (view) verify(b, choice, view, view.table.index, view.range);
  const review = choice.review;
  const proposal = view?.proposal ?? null;
  const reply = await send<{ review: string; proposal: string | null; expiresAtMs: number }>(
    b, { type: "check", review, proposal }, 3,
  );
  if (reply.status !== "current" || reply.review !== review || reply.proposal !== proposal
    || reply.expiresAtMs !== (view ?? choice).expiresAtMs || !current(reply.expiresAtMs, view ? 60 : 120)) throw new Error();
}

function triple(t: WordTable) {
  return [t.index, t.rows, t.columns];
}

export async function wordDigest(b: Audience, view: WordDisclosure) {
  const { file, table, range } = view;
  const raw = encoder.encode(JSON.stringify([
    "taomni.public-word-table.review.v1",
    [b.generation, view.runId, b.taskId, b.dispatchId, view.agentId, b.subscriptionId, view.context,
      view.review, view.proposal, view.expiresAtMs],
    [file.name, file.digest, file.bytes, file.tables.map(triple)],
    triple(table), range, view.cells.map((cell) => [cell.address, cell.kind, cell.value]),
  ]));
  try {
    const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", raw));
    return Array.from(hash, (byte) => byte.toString(16).padStart(2, "0")).join("");
  } finally {
    raw.fill(0);
  }
}

export async function approveWord(
  b: Audience, choice: ChosenWord, view: WordDisclosure, consent: WordConsent, live: () => boolean,
) {
  if (!live() || consent.content !== true || consent.recipient !== true) throw new Error();
  verify(b, choice, view, view.table.index, view.range);
  const { review, proposal, expiresAtMs } = view;
  const projectionDigest = await wordDigest(b, view);
  if (!live() || !current(expiresAtMs, 60)) throw new Error();
  const reply = await send<{ operationId: string; proposal: string; review: string; expiresAtMs: number }>(b, {
    type: "startPublicTable", review, proposal, projectionDigest, confirmed: true,
    acknowledgePublicTable: true, acknowledgeRecipient: true,
  }, 4);
  if (!live() || reply.status !== "started" || !uuid(reply.operationId) || reply.operationId === review
    || reply.operationId === proposal || reply.operationId === b.context || reply.proposal !== proposal
    || reply.review !== review || !current(reply.expiresAtMs, 60) || reply.expiresAtMs > expiresAtMs) throw new Error();
  return reply.operationId;
}
