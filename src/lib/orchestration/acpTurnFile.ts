import { invoke } from "@tauri-apps/api/core";
import { addedInput, disclosureMarker, knownFiles, sameOutput, validOutput, validFollowUp, type AddedInput, type OfflineAnswer } from "./acpOutput";
import { validTurnRecords, validTurnObject, validTurnJsonl, validTurnNdjson } from "./acpTurnRecords";
import { validTurnColumns } from "./acpTurnColumns";
import { validTurnQuotedTable, validTurnTable, validTurnTsv } from "./acpTurnTable";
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
// A selection belongs to the exact answer that opened the picker. Keep its
// reviewed values separately so a changed object cannot carry an old grant.
const snapshots = new WeakMap<Selection, { owner: OfflineAnswer; reviewed: OfflineAnswer }>();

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

export function canSelectJsonl(capabilities: string[]) {
  return canSelectWorkspace(capabilities) && capabilities.includes("acp.turnJsonl");
}

export function canSelectNdjson(capabilities: string[]) {
  return canSelectWorkspace(capabilities) && capabilities.includes("acp.turnNdjson");
}

export function canSelectTsv(capabilities: string[]) {
  return canSelectWorkspace(capabilities) && capabilities.includes("acp.turnTsv");
}

export function canSelectColumns(capabilities: string[]) {
  return canSelectWorkspace(capabilities) && capabilities.includes("acp.turnColumns");
}

export function canSelectObjects(capabilities: string[]) {
  return canSelectWorkspace(capabilities) && capabilities.includes("acp.turnObjects");
}

export function canSelectRecords(capabilities: string[]) {
  return canSelectWorkspace(capabilities) && capabilities.includes("acp.turnRecords");
}

export function canSelectTables(capabilities: string[]) {
  return canSelectWorkspace(capabilities) && capabilities.includes("acp.turnTables");
}

export function canSelectQuotedTables(capabilities: string[]) {
  return canSelectWorkspace(capabilities) && capabilities.includes("acp.turnQuotedTables");
}

function active(answer: OfflineAnswer, series: boolean) {
  return validOutput(answer, answer) && answer.conversation?.canFollow === true && (series || knownFiles(answer).length === 0)
    && answer.conversation.turn < 8 && answer.expiresAtMs > Date.now();
}

// A picker can accept only its own response, path type, marker and
// content grammar. A JSON object per line is distinct from a JSON array.
const formats = {
  workspace: { type: "pickTurnWorkspace", status: "turnWorkspaceReady", marker: undefined, path: /\.(txt|md)$/ },
  source: { type: "pickTurnSources", status: "turnSourcesReady", marker: "sources", path: /\.(rs|py|ts|tsx|js|go|c|h|cpp)$/ },
  table: { type: "pickTurnTables", status: "turnTablesReady", marker: "tables", path: /\.csv$/, check: validTurnTable },
  quotedTable: { type: "pickTurnQuotedTables", status: "turnQuotedTablesReady", marker: "quotedTables", path: /\.csv$/, check: validTurnQuotedTable },
  column: { type: "pickTurnColumns", status: "turnColumnsReady", marker: "columns", path: /\.json$/, check: validTurnColumns },
  object: { type: "pickTurnObjects", status: "turnObjectsReady", marker: "objects", path: /\.json$/, check: validTurnObject },
  record: { type: "pickTurnRecords", status: "turnRecordsReady", marker: "records", path: /\.json$/, check: validTurnRecords },
  tsv: { type: "pickTurnTsv", status: "turnTsvReady", marker: "tsv", path: /\.tsv$/, check: validTurnTsv },
  jsonl: { type: "pickTurnJsonl", status: "turnJsonlReady", marker: "jsonl", path: /\.jsonl$/, check: validTurnJsonl },
  ndjson: { type: "pickTurnNdjson", status: "turnNdjsonReady", marker: "ndjson", path: /\.ndjson$/, check: validTurnNdjson },
} as const;

type GroupKind = keyof typeof formats;

function relative(path: unknown, kind: GroupKind = "workspace"): path is string {
  if (!safeModelText(path, 512) || !formats[kind].path.test(path) || /[\\:*?"<>|\p{Cc}\p{Cf}]/u.test(path)) return false;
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
  const reviewed = structuredClone(answer);
  const scope = target(reviewed);
  const known = knownFiles(reviewed);
  const action = known.length ? { type: "pickFollowingFile", review: reviewed.review, known }
    : { type: "pickTurnFile", review: reviewed.review };
  const reply = await invoke<Record<string, unknown> | null>(command, {
    request: { ...scope, action },
  });
  if (reply === null) return null;
  if (!reply || typeof reply !== "object" || Array.isArray(reply)
    || Object.keys(reply).length !== 13
    || !Object.entries(scope).every(([key, value]) => Object.hasOwn(reply, key) && reply[key] === value)
    || !["status", "review", "relative", "text", "added", "digest", "expiresAtMs"].every((key) => Object.hasOwn(reply, key))
    || reply.status !== "turnFileReady" || reply.review !== reviewed.review) throw new Error();
  const { text, digest, relative: name, expiresAtMs, added } = reply;
  if (!addedInput(added, reviewed.conversation!.turn + 1) || added.turn !== reviewed.conversation!.turn + 1
    || added.release === reviewed.conversation?.original?.release || added.release === reviewed.review
    || known.some((item) => item.release === added.release)) throw new Error();
  const pinned = Object.freeze({ ...added });
  try {
    if (pinned.files !== undefined || !safeText(text) || !relative(name) || typeof digest !== "string" || !/^[a-f0-9]{64}$/.test(digest)
      || typeof expiresAtMs !== "number" || !Number.isSafeInteger(expiresAtMs)
      || expiresAtMs > Math.min(reviewed.expiresAtMs, Date.now() + 120_000)) throw new Error();
    const data = encoder.encode(text);
    if (pinned.bytes !== data.length) throw new Error();
    const sum = new Uint8Array(await crypto.subtle.digest("SHA-256", data));
    if (Array.from(sum, (b) => b.toString(16).padStart(2, "0")).join("") !== digest
      || expiresAtMs <= Date.now() || !sameOutput(answer, reviewed)) throw new Error();
    const snapshot = Object.freeze({ relative: name, text, digest, added: pinned, expiresAtMs });
    snapshots.set(snapshot, { owner: answer, reviewed });
    return snapshot;
  } catch {
    void dismissTurnFile(reviewed, pinned.release);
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
  const saved = snapshots.get(preview);
  if (!saved || saved.owner !== answer || !sameOutput(answer, saved.reviewed)) throw new Error();
  if ("entries" in preview) {
    if (preview.added.files !== preview.entries.length) throw new Error();
    return { kind: "workspace", known: prior, added: preview.added, confirmed: true,
      entries: preview.entries.map(({ ordinal, bytes, digest }) => ({ ordinal, bytes, digest, confirmed: true })) };
  }
  if (preview.added.files !== undefined) throw new Error();
  return { ...(prior.length ? { kind: "extend", known: prior } : { kind: "add" }),
    added: preview.added, digest: preview.digest, confirmed: true };
}

export function turnAction(answer: OfflineAnswer, text: string, preview?: Selection, series = false, workspace = false,
  reviewedSources = false, reviewedTables = false, reviewedRecords = false, reviewedTsv = false, reviewedJsonl = false,
  reviewedNdjson = false, reviewedQuotedTables = false, reviewedObjects = false, reviewedColumns = false) {
  const original = answer.conversation?.original;
  const prior = knownFiles(answer);
  if (!validOutput(answer, answer) || !answer.conversation?.canFollow || !validFollowUp(text) || answer.expiresAtMs <= Date.now()) throw new Error();
  const sources = !!preview?.added.sources || prior.some((item) => item.sources);
  const quotedTables = !!preview?.added.quotedTables || prior.some((item) => item.quotedTables);
  const tables = !!preview?.added.tables || prior.some((item) => item.tables);
  const columns = !!preview?.added.columns || prior.some((item) => item.columns);
  const objects = !!preview?.added.objects || prior.some((item) => item.objects);
  const records = !!preview?.added.records || prior.some((item) => item.records);
  const jsonl = !!preview?.added.jsonl || prior.some((item) => item.jsonl);
  const ndjson = !!preview?.added.ndjson || prior.some((item) => item.ndjson);
  const tsv = !!preview?.added.tsv || prior.some((item) => item.tsv);
  if (reviewedSources !== sources || reviewedTables !== tables || reviewedRecords !== records || reviewedTsv !== tsv
    || reviewedJsonl !== jsonl || reviewedNdjson !== ndjson || reviewedQuotedTables !== quotedTables
    || reviewedObjects !== objects || reviewedColumns !== columns) throw new Error();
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
    const consent = columns
      ? { type: "followTurnColumns", reviewedColumns: true, reviewedObjects: objects, reviewedQuotedTables: quotedTables,
        reviewedNdjson: ndjson, reviewedJsonl: jsonl, reviewedTsv: tsv, reviewedRecords: records, reviewedTables: tables, reviewedSources: sources }
      : objects ? { type: "followTurnObjects", reviewedObjects: true, reviewedQuotedTables: quotedTables, reviewedNdjson: ndjson,
        reviewedJsonl: jsonl, reviewedTsv: tsv, reviewedRecords: records, reviewedTables: tables, reviewedSources: sources }
      : quotedTables ? { type: "followTurnQuotedTables", reviewedQuotedTables: true, reviewedNdjson: ndjson, reviewedJsonl: jsonl,
        reviewedTsv: tsv, reviewedRecords: records, reviewedTables: tables, reviewedSources: sources }
      : ndjson ? { type: "followTurnNdjson", reviewedNdjson: true, reviewedJsonl: jsonl, reviewedTsv: tsv,
        reviewedRecords: records, reviewedTables: tables, reviewedSources: sources }
      : jsonl ? { type: "followTurnJsonl", reviewedJsonl: true, reviewedTsv: tsv, reviewedRecords: records, reviewedTables: tables, reviewedSources: sources }
      : tsv ? { type: "followTurnTsv", reviewedTsv: true, reviewedRecords: records, reviewedTables: tables, reviewedSources: sources }
      : records ? { type: "followTurnRecords", reviewedRecords: true, reviewedTables: tables, reviewedSources: sources }
        : tables ? { type: "followTurnTables", reviewedTables: true, reviewedSources: sources }
          : sources ? { type: "followTurnSources", reviewedSources: true }
            : { type: grouped ? "followTurnWorkspace" : "followTurnFile" };
    return { ...consent, review: answer.review, text, confirmed: true, useOriginal: !!original,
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

async function verifyExcerpt(raw: unknown, ordinal: number, kind: GroupKind): Promise<Excerpt> {
  const format = formats[kind];
  if (!exactFields(raw, ["ordinal", "digest", "relative", "text", "bytes"]) || raw.ordinal !== ordinal
    || !relative(raw.relative, kind) || !safeText(raw.text)
    || ("check" in format && !format.check(raw.text))
    || typeof raw.digest !== "string"
    || !/^[0-9a-f]{64}$/.test(raw.digest)) throw new Error();
  const { relative: name, text, digest, bytes } = raw;
  const data = encoder.encode(text);
  if (bytes !== data.byteLength) throw new Error();
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", data));
  if (Array.from(hash, (b) => b.toString(16).padStart(2, "0")).join("") !== digest) throw new Error();
  return Object.freeze({ relative: name, text, digest, ordinal, bytes: data.byteLength });
}

// Mirror Core's workspace_block. The numbered entries are serialized
// once as JSON and again as the string embedded in the request.
function fitsWorkspaceBlock(entries: readonly Excerpt[]) {
  const body = JSON.stringify({ untrustedPublicWorkspace: entries.map(({ ordinal, text }) => ({ ordinal, text })) });
  return encoder.encode(JSON.stringify(body)).byteLength <= 24 * 1024;
}

export async function pickTurnWorkspace(answer: OfflineAnswer, sources = false, tables = false, records = false): Promise<TurnWorkspace | null> {
  if (Number(sources) + Number(tables) + Number(records) > 1) throw new Error();
  return pickTurnGroup(answer, records ? "record" : tables ? "table" : sources ? "source" : "workspace");
}

export async function pickTurnGroup(answer: OfflineAnswer, kind: GroupKind): Promise<TurnWorkspace | null> {
  if (!Object.hasOwn(formats, kind)) throw new Error();
  const { type, status, marker } = formats[kind];
  if (answer.conversation?.original?.kind !== "snapshot" || !active(answer, true)) throw new Error();
  const reviewed = structuredClone(answer);
  const scope = target(reviewed);
  const known = knownFiles(reviewed);
  const reply = await invoke<unknown>(command, {
    request: { ...scope, action: {
      type, review: reviewed.review, known,
    } },
  });
  if (reply === null) return null;
  if (!exactFields(reply, [...Object.keys(scope), "status", "review", "entries", "added", "expiresAtMs"])
    || !Object.entries(scope).every(([key, value]) => reply[key] === value)
    || reply.status !== status || reply.review !== reviewed.review) throw new Error();
  const { entries, added, expiresAtMs } = reply;
  const next = reviewed.conversation!.turn + 1;
  if (!addedInput(added, next) || added.turn !== next || !added.files || added.release === reviewed.conversation!.original!.release
    || added.release === reviewed.review || known.some((entry) => entry.release === added.release)) throw new Error();
  const pinned = Object.freeze({ ...added });
  try {
    if (disclosureMarker(pinned) !== marker
      || !Array.isArray(entries) || entries.length !== pinned.files
      || typeof expiresAtMs !== "number" || !Number.isSafeInteger(expiresAtMs)
      || expiresAtMs <= Date.now() || expiresAtMs > Math.min(reviewed.expiresAtMs, Date.now() + 120_000)) throw new Error();
    const verified = await Promise.all(Array.from(entries, (entry, i) => verifyExcerpt(entry, i + 1, kind)));
    const names = new Set(verified.map((entry) => entry.relative.toLowerCase()));
    if (names.size !== verified.length || verified.reduce((sum, entry) => sum + entry.bytes, 0) !== pinned.bytes
      || !fitsWorkspaceBlock(verified)
      || expiresAtMs <= Date.now() || !sameOutput(answer, reviewed)) throw new Error();
    const snapshot = Object.freeze({ added: pinned, entries: Object.freeze(verified), expiresAtMs });
    snapshots.set(snapshot, { owner: answer, reviewed });
    return snapshot;
  } catch {
    void dismissTurnFile(reviewed, pinned.release);
    throw new Error();
  }
}
