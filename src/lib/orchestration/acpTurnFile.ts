import { invoke } from "@tauri-apps/api/core";
import { addedInput, knownFiles, validOutput, validFollowUp, type AddedInput, type OfflineAnswer } from "./acpOutput";
import { validTurnRecords } from "./acpTurnRecords";
import { validTurnTable } from "./acpTurnTable";
import { safeModelText } from "./plainModelText";

const command = "orchestration_acp_background";
const encoder = new TextEncoder();

export type TurnPreview = {
  relative: string;
  digest: string;
  text: string;
  added: AddedInput;
  expiresAtMs: number;
};

export type Excerpt = Pick<TurnPreview, "relative" | "text" | "digest"> & {
  ordinal: number;
  bytes: number;
};

export type TurnWorkspace = Pick<TurnPreview, "added" | "expiresAtMs"> & { entries: readonly Excerpt[] };
export type Selection = TurnPreview | TurnWorkspace;
const snapshots = new WeakMap<TurnWorkspace, OfflineAnswer>();

export function canAttach(capabilities: string[]) {
  return ["acp.textOutput", "acp.textFollowup", "acp.document", "acp.contextFollowup", "acp.turnDocument"]
    .every((cap) => capabilities.includes(cap));
}

function target(answer: OfflineAnswer) {
  const { generation, runId, taskId, dispatchId, peerRef, revision } = answer;
  return { generation, runId, taskId, dispatchId, peerRef, revision };
}

export function canExtend(capabilities: string[]) {
  return canAttach(capabilities) && capabilities.includes("acp.turnDocumentSeries");
}

export function canSelectWorkspace(capabilities: string[]) {
  return canExtend(capabilities) && capabilities.includes("acp.workspaceSnapshot")
    && capabilities.includes("acp.turnWorkspace");
}

export function canSelectSources(capabilities: string[]) {
  return canSelectWorkspace(capabilities) && capabilities.includes("acp.turnSources");
}

export function canSelectRecords(capabilities: string[]) {
  return canSelectWorkspace(capabilities) && capabilities.includes("acp.turnRecords");
}

export function canSelectTables(capabilities: string[]) {
  return canSelectWorkspace(capabilities) && capabilities.includes("acp.turnTables");
}

function active(answer: OfflineAnswer, series: boolean) {
  return validOutput(answer, answer) && answer.conversation?.canFollow === true && (series || knownFiles(answer).length === 0)
    && answer.conversation.turn < 8 && answer.expiresAtMs > Date.now();
}

function relative(path: unknown, sources = false, tables = false, records = false): path is string {
  const formats = records ? /\.json$/ : tables ? /\.csv$/ : sources ? /\.(rs|py|ts|tsx|js|go|c|h|cpp)$/ : /\.(txt|md)$/;
  if (!safeModelText(path, 512) || !formats.test(path) || /[\\:*?"<>|\p{Cc}\p{Cf}]/u.test(path)) return false;
  const parts = path.split("/");
  return parts.length <= 16 && parts.every((part) => part && part === part.trim()
    && !part.startsWith(".") && !part.endsWith(".") && encoder.encode(part).length <= 160);
}

function safeText(text: unknown): text is string {
  return safeModelText(text, 4096) && !/[\u2028\u2029\ud800-\udfff]|\r(?!\n)/u.test(text)
    && !/(?:password|passwd|secret|token|api[_-]?key|access[_-]?key|authorization|cookie)["']?\s*[:=]\s*\S/i.test(text)
    && !/\b(?:basic|bearer)\s+\S+|vault:|:\/\/[^/\s@]+:[^/\s@]+@|(?:gh[pousr]_|sk-|xox[baprs]-|AKIA|ASIA)[\w-]{8,}/i.test(text)
    && !/\beyJ[\w-]{6,}\.[\w-]{8,}\.[\w-]{8,}|[?&](?:sig|x-amz-signature|x-goog-signature|access_token)=/i.test(text);
}

export async function pickTurnFile(answer: OfflineAnswer, series = false): Promise<TurnPreview | null> {
  if (!active(answer, series)) throw new Error();
  const scope = target(answer);
  const known = knownFiles(answer);
  const action = known.length ? { type: "pickFollowingFile", review: answer.review, known }
    : { type: "pickTurnFile", review: answer.review };
  const reply = await invoke<Record<string, unknown> | null>(command, {
    request: { ...scope, action },
  });
  if (reply === null) return null;
  if (!reply || typeof reply !== "object" || Array.isArray(reply)
    || Object.keys(reply).length !== 13
    || !Object.entries(scope).every(([key, value]) => Object.hasOwn(reply, key) && reply[key] === value)
    || !["status", "review", "relative", "text", "added", "digest", "expiresAtMs"].every((key) => Object.hasOwn(reply, key))
    || reply.status !== "turnFileReady" || reply.review !== answer.review) throw new Error();
  const { text, digest, relative: name, expiresAtMs, added } = reply;
  if (!addedInput(added, answer.conversation!.turn + 1) || added.turn !== answer.conversation!.turn + 1
    || added.release === answer.conversation?.original?.release || added.release === answer.review
    || known.some((item) => item.release === added.release)) throw new Error();
  try {
    if (added.files !== undefined || !safeText(text) || !relative(name) || typeof digest !== "string" || !/^[a-f0-9]{64}$/.test(digest)
      || typeof expiresAtMs !== "number" || !Number.isSafeInteger(expiresAtMs)
      || expiresAtMs > Math.min(answer.expiresAtMs, Date.now() + 120_000)) throw new Error();
    const data = encoder.encode(text);
    if (added.bytes !== data.length) throw new Error();
    const sum = new Uint8Array(await crypto.subtle.digest("SHA-256", data));
    if (Array.from(sum, (b) => b.toString(16).padStart(2, "0")).join("") !== digest
      || expiresAtMs <= Date.now() || !active(answer, series)) throw new Error();
    return { relative: name, text, digest, added, expiresAtMs };
  } catch {
    void dismissTurnFile(answer, added.release);
    throw new Error();
  }
}

// Revocation is deliberately narrow. A late response cannot cancel a fresh
// selection, and an already queued transfer cannot be replayed or withdrawn here.
export async function dismissTurnFile(answer: OfflineAnswer, release: string) {
  try {
    const ack = await invoke<{ dismissed: boolean }>(command, {
      request: { ...target(answer), action: { type: "dismissTurnFile", review: answer.review, release } },
    });
    return ack?.dismissed === true && Object.keys(ack).length === 1;
  } catch {
    return false;
  }
}

function approvals(preview: Selection, prior: AddedInput[], answer: OfflineAnswer) {
  if ("entries" in preview) {
    if (snapshots.get(preview) !== answer || preview.added.files !== preview.entries.length) throw new Error();
    return { kind: "workspace", known: prior, added: preview.added, confirmed: true,
      entries: preview.entries.map(({ ordinal, bytes, digest }) => ({ ordinal, bytes, digest, confirmed: true })) };
  }
  if (preview.added.files !== undefined) throw new Error();
  return { ...(prior.length ? { kind: "extend", known: prior } : { kind: "add" }),
    added: preview.added, digest: preview.digest, confirmed: true };
}

export function turnAction(answer: OfflineAnswer, text: string, preview?: Selection, series = false, workspace = false,
  reviewedSources = false, reviewedTables = false, reviewedRecords = false) {
  const original = answer.conversation?.original;
  const prior = knownFiles(answer);
  if (!validOutput(answer, answer) || !answer.conversation?.canFollow || !validFollowUp(text) || answer.expiresAtMs <= Date.now()) throw new Error();
  const sources = !!preview?.added.sources || prior.some((item) => item.sources);
  const tables = !!preview?.added.tables || prior.some((item) => item.tables);
  const records = !!preview?.added.records || prior.some((item) => item.records);
  if (reviewedSources !== sources || reviewedTables !== tables || reviewedRecords !== records) throw new Error();
  if (preview || prior.length) {
    if (!series && (prior.length > 1 || (preview && prior.length))) throw new Error();
    if (preview && (!active(answer, series) || preview.expiresAtMs <= Date.now()
      || preview.expiresAtMs > answer.expiresAtMs || !addedInput(preview.added, answer.conversation.turn + 1)
      || preview.added.turn !== answer.conversation.turn + 1 || preview.added.release === original?.release
      || prior.some((item) => item.release === preview.added.release))) throw new Error();
    const grouped = !!preview?.added.files || prior.some((item) => item.files);
    if (grouped && (!workspace || !series || original?.kind !== "snapshot")) throw new Error();
    const approval = preview
      ? approvals(preview, prior, answer)
      : prior.length > 1 ? { kind: "reuseAll", known: prior, confirmed: true }
        : { kind: "reuse", added: prior[0], confirmed: true };
    return { type: records ? "followTurnRecords" : tables ? "followTurnTables" : sources ? "followTurnSources" : grouped ? "followTurnWorkspace" : "followTurnFile",
      ...(records ? { reviewedRecords: true, reviewedTables: tables, reviewedSources: sources }
        : tables ? { reviewedTables: true, reviewedSources: sources } : sources ? { reviewedSources: true } : {}),
      review: answer.review, text, confirmed: true, useOriginal: !!original,
      ...(original ? { original } : {}), approval };
  }
  return original
    ? { type: "followContext", review: answer.review, text, confirmed: true, useOriginal: true, original }
    : { type: "followText", review: answer.review, text, confirmed: true };
}

function exactFields(value: unknown, names: string[]): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value)
    && Object.keys(value).length === names.length && names.every((name) => Object.hasOwn(value, name));
}

async function verifyExcerpt(raw: unknown, ordinal: number, sources: boolean, tables: boolean, records: boolean): Promise<Excerpt> {
  if (!exactFields(raw, ["ordinal", "digest", "relative", "text", "bytes"]) || raw.ordinal !== ordinal
    || !relative(raw.relative, sources, tables, records) || !safeText(raw.text)
    || (tables && !validTurnTable(raw.text)) || (records && !validTurnRecords(raw.text))
    || typeof raw.digest !== "string"
    || !/^[0-9a-f]{64}$/.test(raw.digest)) throw new Error();
  const { relative: name, text, digest, bytes } = raw;
  const data = encoder.encode(text);
  if (bytes !== data.byteLength) throw new Error();
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", data));
  if (Array.from(hash, (b) => b.toString(16).padStart(2, "0")).join("") !== digest) throw new Error();
  return Object.freeze({ relative: name, text, digest, ordinal, bytes: data.byteLength });
}

export async function pickTurnWorkspace(answer: OfflineAnswer, sources = false, tables = false, records = false): Promise<TurnWorkspace | null> {
  const original = answer.conversation?.original;
  if (Number(sources) + Number(tables) + Number(records) > 1 || original?.kind !== "snapshot" || !active(answer, true)) throw new Error();
  const scope = target(answer);
  const known = knownFiles(answer);
  const reply = await invoke<unknown>(command, {
    request: { ...scope, action: {
      type: records ? "pickTurnRecords" : tables ? "pickTurnTables" : sources ? "pickTurnSources" : "pickTurnWorkspace", review: answer.review, known,
    } },
  });
  if (reply === null) return null;
  if (!exactFields(reply, [...Object.keys(scope), "status", "review", "entries", "added", "expiresAtMs"])
    || !Object.entries(scope).every(([key, value]) => reply[key] === value)
    || reply.status !== (records ? "turnRecordsReady" : tables ? "turnTablesReady" : sources ? "turnSourcesReady" : "turnWorkspaceReady") || reply.review !== answer.review) throw new Error();
  const { entries, added, expiresAtMs } = reply;
  const next = answer.conversation!.turn + 1;
  if (!addedInput(added, next) || added.turn !== next || !added.files || added.release === original.release
    || added.release === answer.review || known.some((entry) => entry.release === added.release)) throw new Error();
  const pinned = Object.freeze({ ...added });
  try {
    if (!!pinned.sources !== sources || !!pinned.tables !== tables || !!pinned.records !== records
      || !Array.isArray(entries) || entries.length !== pinned.files
      || typeof expiresAtMs !== "number" || !Number.isSafeInteger(expiresAtMs)
      || expiresAtMs <= Date.now() || expiresAtMs > Math.min(answer.expiresAtMs, Date.now() + 120_000)) throw new Error();
    const verified = await Promise.all(Array.from(entries, (entry, i) => verifyExcerpt(entry, i + 1, sources, tables, records)));
    const names = new Set(verified.map((entry) => entry.relative.toLowerCase()));
    if (names.size !== verified.length || verified.reduce((sum, entry) => sum + entry.bytes, 0) !== pinned.bytes
      || expiresAtMs <= Date.now() || !active(answer, true)) throw new Error();
    const snapshot = Object.freeze({ added: pinned, entries: Object.freeze(verified), expiresAtMs });
    snapshots.set(snapshot, answer);
    return snapshot;
  } catch {
    void dismissTurnFile(answer, pinned.release);
    throw new Error();
  }
}
