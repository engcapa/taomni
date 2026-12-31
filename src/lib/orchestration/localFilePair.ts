// No caller path, data or dispatch. One original picker, exact owner and
// independent consent. A ready reply never contains the requested metadata.
import { invoke } from "@tauri-apps/api/core";
import { safeWorkbookText, type Owner } from "./localWorkbook";
import { fields, time, uuid } from "./workerOperation";

export const filePairCapability = "fs.ownerFilePair";

interface Bound {
  kind: "filePair";
  context: string;
  review: string;
  expiresAtMs: number;
}
export interface FilePair extends Bound { names: [string, string] }
export interface PairReview extends FilePair { decision: string }
export type Order = "first" | "second" | "equal";
interface Attributes { name: string; sizeBytes: string; modifiedAtMs: number }
export interface Comparison {
  files: [Attributes, Attributes];
  differenceBytes: string;
  larger: Order;
  later: Order;
}

type PairCommand =
  | { type: "choosePair" }
  | { type: "reviewPair"; review: string }
  | { type: "comparePair"; review: string; decision: string; confirmed: true; privateOnly: true }
  | { type: "revealPair"; review: string; decision: string }
  | { type: "checkPair"; review: string; decision: string | null; visible: boolean }
  | { type: "clear"; review?: string };

export type FilePairRequest = Owner & { kind: "filePair"; command: PairCommand };

async function request<T>(owner: Owner, command: PairCommand) {
  const { generation, subscriptionId, context } = owner;
  if (!generation || !subscriptionId || subscriptionId.length > 128 || !uuid(context)) throw new Error();
  const request: FilePairRequest = { generation, subscriptionId, context, command, kind: "filePair" };
  const result = await invoke<T & Pick<Bound, "kind" | "context">>("orchestration_local_workbook", { request });
  if (result?.kind !== "filePair" || result.context !== context) throw new Error();
  return result;
}

function current(expiresAtMs: number) {
  const now = Date.now();
  return time(expiresAtMs) && expiresAtMs > now && expiresAtMs <= now + 120000;
}

function safeName(name: string) {
  if (typeof name !== "string" || !safeWorkbookText(name) || name.length > 72) return false;
  const match = /^([a-z0-9](?:[a-z0-9 _-]*[a-z0-9])?)\.(txt|md|csv|pdf|docx|xlsx|zip|png)$/i.exec(name);
  if (!match || match[0] !== name) return false;
  const stem = match[1];
  return !/^(con|aux|prn|nul|com[1-9]|lpt[1-9]|id_ecdsa|id_ed25519|authorized_keys|kubeconfig|netrc|shadow)$/i.test(stem)
    && !/secret|passw|passcode|passphrase|credential|token|bearer|apikey|accesskey|privatekey|idrs|cookie|vault|authkey|sessionkey/i
      .test(stem.replace(/[ _-]/g, ""));
}

function pair(values: unknown[]) {
  return Array.isArray(values) && values.length === 2 && Object.keys(values).length === 2;
}

function valid(owner: Owner, file: FilePair) {
  if (!fields(file, 5) || file.kind !== "filePair" || file.context !== owner.context
    || !uuid(file.review) || file.review === owner.context || !current(file.expiresAtMs) || !pair(file.names)) return false;
  const [a, b] = file.names;
  return safeName(a) && safeName(b) && a < b && a.toLowerCase() !== b.toLowerCase();
}

function binding(file: FilePair, reply: Bound) {
  return reply.kind === file.kind && reply.context === file.context && reply.review === file.review
    && current(reply.expiresAtMs) && reply.expiresAtMs === file.expiresAtMs;
}

function exact(file: FilePair, choice: PairReview) {
  return fields(choice, 6) && binding(file, choice) && uuid(choice.decision)
    && choice.decision !== file.context && choice.decision !== file.review && pair(choice.names)
    && choice.names[0] === file.names[0] && choice.names[1] === file.names[1];
}

function bytes(raw: string) {
  if (typeof raw !== "string" || !/^(0|[1-9]\d{0,18})$/.test(raw) || BigInt(raw) > 9223372036854775807n) {
    throw new Error();
  }
  return BigInt(raw);
}

function validate(file: FilePair, result: Comparison) {
  if (!fields(result, 4) || !pair(result.files)) throw new Error();
  for (const [index, row] of result.files.entries()) {
    if (!fields(row, 3) || row.name !== file.names[index] || !Number.isSafeInteger(row.modifiedAtMs)
      || row.modifiedAtMs < 0 || row.modifiedAtMs > 253402300799999 || Object.is(row.modifiedAtMs, -0)) throw new Error();
  }
  const [a, b] = result.files;
  const delta = bytes(a.sizeBytes) - bytes(b.sizeBytes);
  const compare = (d: number | bigint) => d > 0 ? "first" : d < 0 ? "second" : "equal";
  if (bytes(result.differenceBytes) !== (delta < 0n ? -delta : delta)
    || result.larger !== compare(delta) || result.later !== compare(a.modifiedAtMs - b.modifiedAtMs)) throw new Error();
  return result;
}

export async function chooseFilePair(owner: Owner) {
  const file = await request<FilePair & { cancelled?: true }>(owner, { type: "choosePair" });
  if (fields(file, 3) && file.cancelled === true) return null;
  if (!valid(owner, file)) throw new Error();
  return file as FilePair;
}

export async function clearFilePair(owner: Owner, review?: string) {
  if (review !== undefined && !uuid(review)) throw new Error();
  const result = await request<{ cleared: true }>(owner, review ? { type: "clear", review } : { type: "clear" });
  if (!fields(result, 3) || result.cleared !== true) throw new Error();
}

export async function reviewFilePair(owner: Owner, file: FilePair) {
  if (!valid(owner, file)) throw new Error();
  const result = await request<PairReview>(owner, { type: "reviewPair", review: file.review });
  if (!exact(file, result)) throw new Error();
  return result;
}

export async function checkFilePair(owner: Owner, file: FilePair, choice?: PairReview, visible = false) {
  if (!valid(owner, file) || (choice ? !exact(file, choice) : visible)) throw new Error();
  const decision = choice?.decision ?? null;
  const result = await request<Bound & { decision: string | null; visible: boolean }>(
    owner, { type: "checkPair", review: file.review, decision, visible },
  );
  if (!fields(result, 6) || !binding(file, result) || result.decision !== decision || result.visible !== visible) {
    throw new Error();
  }
}

export async function readFilePair(owner: Owner, file: FilePair, choice: PairReview, signal: AbortSignal) {
  if (signal.aborted || !valid(owner, file) || !exact(file, choice)) throw new Error();
  const { review, decision } = choice;
  const ready = await request<Bound & { decision: string; ready: true }>(owner, {
    type: "comparePair", review, decision, confirmed: true, privateOnly: true,
  });
  if (signal.aborted || !fields(ready, 6) || !binding(file, ready) || ready.decision !== decision
    || ready.ready !== true || !exact(file, choice)) throw new Error();
  const reply = await request<Bound & { decision: string; comparison: Comparison }>(
    owner, { type: "revealPair", review, decision },
  );
  if (signal.aborted || !fields(reply, 6) || !binding(file, reply) || reply.decision !== decision) throw new Error();
  const result = validate(file, reply.comparison);
  await checkFilePair(owner, file, choice, true);
  if (signal.aborted || !current(file.expiresAtMs)) throw new Error();
  return result;
}
