import { readAcpPeer } from "./acpPeer";
import type { OrchestrationTask } from "./ipc";
import { safeModelText } from "./plainModelText";

export type OutputTarget = {
  generation: string;
  runId: string;
  taskId: string;
  dispatchId: string;
  revision: string;
  peerRef: string;
};

export type AddedInput = { turn: number; release: string; bytes: number; files?: number; sources?: true; tables?: true; quotedTables?: true; records?: true; objects?: true; columns?: true; tsv?: true; jsonl?: true; ndjson?: true };

export type OriginalInput = { kind: "snapshot" | "document"; files: number; release: string };

export type OfflineAnswer = OutputTarget & {
  status: "textReady";
  conversation?: { turn: number; canFollow: boolean; original?: OriginalInput; added?: AddedInput; documents?: AddedInput[] };
  messages: string[];
  expiresAtMs: number;
  review: string;
};

export function outputTarget(generation: string, task: OrchestrationTask | undefined, configured: unknown): OutputTarget | null {
  const peer = readAcpPeer(configured);
  if (!generation || !peer?.isolation || !task || task.agentId !== "acp-v2" || task.acpOutputPeerRef !== peer.peerRef
    || task.planOnly !== false || !task.runId || !task.id || !task.activeDispatchId || task.parentTaskId != null
    || task.attemptCount !== 1 || task.slotHeld !== false || task.state !== "running" || task.dispatchState !== "active"
    || task.requestedScope?.length !== 1 || task.requestedScope[0] !== "worktree:read"
    || typeof task.revision !== "string" || !/^[1-9][0-9]{0,18}$/.test(task.revision)
    || task.acpRecovery || task.acpBackground || task.acpInterruption || task.acpResident) return null;
  return { generation, runId: task.runId, taskId: task.id, dispatchId: task.activeDispatchId,
    revision: task.revision, peerRef: peer.peerRef };
}

const fields = ["generation", "runId", "taskId", "dispatchId", "revision", "peerRef"] as const;

function matches(value: unknown, target: OutputTarget, extra: string[]): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value)
    && Object.keys(value).length === fields.length + extra.length
    && fields.every((key) => Object.hasOwn(value, key) && (value as OutputTarget)[key] === target[key])
    && extra.every((key) => Object.hasOwn(value, key));
}

function originalInput(value: unknown): value is OriginalInput {
  if (!value || typeof value !== "object" || Array.isArray(value) || Object.keys(value).length !== 3
    || !["kind", "files", "release"].every((field) => Object.hasOwn(value, field))) return false;
  const { kind, files, release } = value as OriginalInput;
  return typeof release === "string" && /^[0-9a-f]{64}$/.test(release) && !/^0+$/.test(release)
    && Number.isSafeInteger(files) && (kind === "document" ? files === 1 : kind === "snapshot" && files >= 2 && files <= 8);
}

function sameOriginal(item: unknown, initial?: OriginalInput) {
  if (initial === undefined) return item === undefined;
  return originalInput(initial) && originalInput(item) && initial.release === item.release
    && initial.kind === item.kind && initial.files === item.files;
}

const disclosureMarkers = ["tables", "quotedTables", "sources", "records", "objects", "columns", "tsv", "jsonl", "ndjson"] as const;

export function disclosureMarker(added: AddedInput) {
  return disclosureMarkers.find((key) => Object.hasOwn(added, key));
}

export function addedInput(value: unknown, turn: number): value is AddedInput {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const entry = value as AddedInput;
  const markers = disclosureMarkers.filter((marker) => Object.hasOwn(entry, marker));
  if (Object.keys(entry).length !== 3 + Number(Object.hasOwn(entry, "files")) + markers.length
    || !["turn", "release", "bytes"].every((field) => Object.hasOwn(entry, field))) return false;
  if (markers.length > 1 || (markers.length && (entry[markers[0]] !== true || !Object.hasOwn(entry, "files")))) return false;
  if (Object.hasOwn(entry, "files") && (!Number.isInteger(entry.files) || entry.files! < 2 || entry.files! > 8)) return false;
  const count = entry.files ?? 1;
  return Number.isInteger(entry.turn) && entry.turn >= 2 && entry.turn <= turn && turn <= 8
    && Number.isInteger(entry.bytes) && entry.bytes >= count && entry.bytes <= Math.min(16384, count * 4096)
    && typeof entry.release === "string" && /^[a-f0-9]{64}$/.test(entry.release) && !/^0+$/.test(entry.release);
}

export function sameAdded(value: unknown, added?: AddedInput) {
  return added === undefined ? value === undefined
    : addedInput(added, 8) && addedInput(value, added.turn) && value.turn === added.turn
      && value.bytes === added.bytes && value.release === added.release && value.files === added.files
      && disclosureMarker(value) === disclosureMarker(added);
}

export function knownFiles(answer: OfflineAnswer | undefined): AddedInput[] {
  const view = answer?.conversation;
  return view?.documents ?? (view?.added ? [view.added] : []);
}

function documents(value: unknown, turn: number, original?: OriginalInput): value is AddedInput[] {
  if (!Array.isArray(value) || value.length < 2 || value.length >= turn) return false;
  let last = 1;
  const seen = new Set<string>();
  if (original) seen.add(original.release);
  for (const item of value) {
    if (!addedInput(item, turn) || item.turn <= last || seen.has(item.release)) return false;
    last = item.turn;
    seen.add(item.release);
  }
  return true;
}

function exactDocuments(value: unknown, expected?: AddedInput[]) {
  return expected === undefined ? value === undefined
    : documents(value, 8) && value.length === expected.length && value.every((item, i) => sameAdded(item, expected[i]));
}

function conversation(value: unknown): boolean {
  if (!value || typeof value !== "object" || Array.isArray(value)
    || !Object.hasOwn(value, "turn") || !Object.hasOwn(value, "canFollow")) return false;
  const attached = Object.hasOwn(value, "original");
  const later = Object.hasOwn(value, "added");
  const several = Object.hasOwn(value, "documents");
  const { turn, canFollow, original, added, documents: all } = value as NonNullable<OfflineAnswer["conversation"]>;
  if (Object.keys(value).length !== 2 + Number(attached) + Number(later || several) || (later && several)
    || (attached && !originalInput(original)) || (later && (!addedInput(added, turn) || original?.release === added.release))
    || (several && !documents(all, turn, original))) return false;
  if (original?.kind !== "snapshot" && (added?.files || all?.some((entry) => entry.files))) return false;
  return Number.isInteger(turn) && turn > 0 && turn <= 8 && typeof canFollow === "boolean" && (!canFollow || turn < 8);
}

export function validFollowUp(value: string) {
  return safeModelText(value, 2048) && value === value.trim() && !/[\t\r\n\u2028\u2029\ud800-\udfff]/u.test(value)
    && !/(?:password|passwd|secret|token|api[_-]?key|access[_-]?key|authorization|cookie)["']?\s*[:=]\s*\S/i.test(value)
    && !/\b(?:basic|bearer)\s+\S+|vault:|:\/\/[^/\s@]+:[^/\s@]+@|(?:gh[pousr]_|sk-|xox[baprs]-|AKIA|ASIA)[\w-]{8,}/i.test(value)
    && !/\beyJ[\w-]{6,}\.[\w-]{8,}\.[\w-]{8,}|[?&](?:sig|x-amz-signature|x-goog-signature|access_token)=/i.test(value);
}

export function queuedFollowUp(value: unknown, answer: OfflineAnswer, now = Date.now(),
  selection?: { added: AddedInput; expiresAtMs: number }) {
  if (!validOutput(answer, answer, now) || !answer.conversation) return false;
  const seen = knownFiles(answer);
  if (selection && (!addedInput(selection.added, answer.conversation.turn + 1) || selection.added.release === answer.review
    || (!!selection.added.files && answer.conversation.original?.kind !== "snapshot")
    || seen.some((item) => item.release === selection.added.release)
    || selection.added.turn !== answer.conversation.turn + 1 || selection.added.release === answer.conversation.original?.release
    || !Number.isSafeInteger(selection.expiresAtMs) || selection.expiresAtMs > answer.expiresAtMs)) return false;
  const files = selection ? [...seen, selection.added] : seen;
  const added = files.length === 1 ? files[0] : undefined;
  const all = files.length > 1 ? files : undefined;
  const original = answer.conversation?.original;
  const required = ["status", "review", "turn", "expiresAtMs"];
  if (original) required.push("original");
  if (added) required.push("added");
  if (all) required.push("documents");
  return answer.conversation?.canFollow === true && matches(value, answer, required) && sameOriginal(value.original, original)
    && sameAdded(value.added, added) && exactDocuments(value.documents, all)
    && value.status === "followQueued" && value.review === answer.review && value.turn === answer.conversation.turn + 1
    && typeof value.expiresAtMs === "number" && Number.isSafeInteger(value.expiresAtMs) && value.expiresAtMs > now
    && value.expiresAtMs <= Math.min(selection?.expiresAtMs ?? answer.expiresAtMs, now + 120_000);
}

export function validOutput(value: unknown, target: OutputTarget, now = Date.now()): value is OfflineAnswer {
  const extra = ["status", "messages", "review", "expiresAtMs"];
  if (value && typeof value === "object" && Object.hasOwn(value, "conversation")) {
    const answer = value as OfflineAnswer;
    if (!conversation(answer.conversation) || answer.conversation?.original?.release === answer.review
      || knownFiles(answer).some((item) => item.release === answer.review)) return false;
    extra.push("conversation");
  }
  if (!matches(value, target, extra) || value.status !== "textReady"
    || typeof value.review !== "string" || !/^[a-f0-9]{64}$/.test(value.review)
    || typeof value.expiresAtMs !== "number" || !Number.isSafeInteger(value.expiresAtMs)
    || value.expiresAtMs <= now || value.expiresAtMs > now + 300_000
    || !Array.isArray(value.messages) || !value.messages.length || value.messages.length > 8) return false;
  const safe = (text: unknown) => safeModelText(text, 32768) && !/[\ud800-\udfff]/u.test(text)
    && !/(?:vault:|[?&](?:sig|x-amz-signature|x-goog-signature|access_token)=)/i.test(text)
    && !/(?:password|passwd|secret|token|api[_-]?key|access[_-]?key|authorization|cookie)["']?\s*[:=]\s*\S/i.test(text)
    && !/\b(?:basic|bearer)\s+\S{6,}/i.test(text);
  for (const message of value.messages) if (!safe(message)) return false;
  return safe(value.messages.join(""));
}

export function sameOutput(value: unknown, answer: OfflineAnswer): boolean {
  return validOutput(value, answer) && value.review === answer.review && value.expiresAtMs === answer.expiresAtMs
    && value.conversation?.turn === answer.conversation?.turn && value.conversation?.canFollow === answer.conversation?.canFollow
    && sameOriginal(value.conversation?.original, answer.conversation?.original)
    && sameAdded(value.conversation?.added, answer.conversation?.added)
    && exactDocuments(value.conversation?.documents, answer.conversation?.documents)
    && value.messages.length === answer.messages.length && value.messages.every((text, i) => text === answer.messages[i]);
}

export function outputReceipt(value: unknown, answer: OfflineAnswer, accepted: boolean) {
  return matches(value, answer, ["status", "review", "outcome"]) && value.status === "reportAccepted"
    && value.review === answer.review && value.outcome === (accepted ? "succeeded" : "failed");
}
