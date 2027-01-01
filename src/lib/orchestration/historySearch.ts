import { invoke } from "@tauri-apps/api/core";
import { fields, uuid } from "./workerOperation";

export const historySources = ["objective", "tasks", "events", "sessions"] as const;
export type HistorySource = (typeof historySources)[number];

export interface HistoryContext {
  runId: string;
  generation: string;
}

export interface HistoryBinding {
  source: HistorySource;
  indexRef: string;
  revision: number;
}

export interface HistoryIndex extends HistoryBinding {
  state: "partial" | "ready" | "limited" | "stale";
  indexed: number;
  excluded: number;
}

export interface HistoryHits extends HistoryBinding {
  entities: string[];
  more: boolean;
}

export interface HistorySnapshot extends HistoryContext {
  indexes: HistoryIndex[];
  results: HistoryHits[] | null;
}

export type HistoryCommand =
  | { type: "status" }
  | { type: "start"; source: HistorySource; previous?: HistoryBinding; confirmed: true }
  | { type: "continue"; current: HistoryBinding }
  | { type: "forget"; current: HistoryBinding; confirmed: true }
  | { type: "query"; query: string; indexes: HistoryBinding[] };

export function historyBinding({ source, indexRef, revision }: HistoryBinding): HistoryBinding {
  return { source, indexRef, revision };
}

export function sameHistoryIndex(left: HistoryBinding | undefined, right: HistoryBinding) {
  return !!left && left.source === right.source && left.indexRef === right.indexRef && left.revision === right.revision;
}

export function sameIndex(a: HistoryIndex, b: HistoryIndex) {
  return sameHistoryIndex(a, b) && a.state === b.state && a.indexed === b.indexed && a.excluded === b.excluded;
}

// Only a partial index can add pages. Invalidation consumes one revision
// without changing either count. A rebuild always has a fresh reference.
export function compatibleIndexes(previous: readonly HistoryIndex[], rows: readonly HistoryIndex[]) {
  return rows.every((row) => {
    const old = previous.find((item) => item.indexRef === row.indexRef);
    if (!old) return true;
    if (old.source !== row.source || row.revision < old.revision) return false;
    if (old.revision === row.revision) return sameIndex(old, row);
    if (old.state === "stale") return false;
    const pages = row.revision - old.revision - (row.state === "stale" ? 1 : 0);
    if (!pages) return row.indexed === old.indexed && row.excluded === old.excluded;
    return old.state === "partial" && row.indexed >= old.indexed && row.excluded >= old.excluded;
  });
}

export function searchable(index: HistoryIndex) {
  return index.state === "ready" || index.state === "limited";
}

// Mirror the public search exclusions for query text and legacy IDs.
// Only Core has access to the current owner's registered secret values.
function restricted(value: string) {
  return /[\p{Cc}\p{Cs}\u202a-\u202e\u2066-\u2069]/u.test(value)
    || /-----BEGIN [A-Z0-9 ]*(PRIVATE KEY|CERTIFICATE|PGP MESSAGE)-----/iu.test(value)
    || /(^|[^a-z0-9])(?:gh[pousr]_|github_pat_|sk-|xox[baprs]-|AKIA|ASIA)[a-z0-9_-]{8,}/iu.test(value)
    || /(?:^|[^\p{Alphabetic}\p{M}\p{Nd}\p{Pc}\u200c\u200d])(?:bearer|basic)\p{White_Space}+[a-z0-9+/_.~=-]{6,}/iu.test(value)
    || /(?:password|passwd|secret|token|api[_-]?key|access[_-]?key|authorization|cookie)["']?\p{White_Space}*[:=]\p{White_Space}*\P{White_Space}/iu.test(value)
    || /(?:vault:|[?&](?:sig|x-amz-signature|x-goog-signature|access_token)=)/iu.test(value)
    || /[a-z][a-z0-9+.-]*:\/\/[^/\p{White_Space}@]+:[^/\p{White_Space}@]+@/iu.test(value)
    || /(?:^|[^\p{Alphabetic}\p{M}\p{Nd}\p{Pc}\u200c\u200d])eyJ[a-zA-Z0-9_-]{6,}\.[a-zA-Z0-9_-]{8,}\.[a-zA-Z0-9_-]{8,}/u.test(value);
}

export function allowedQuery(input: string) {
  if (typeof input !== "string" || input.length > 256 || new TextEncoder().encode(input).length > 256
    || restricted(input)) return false;
  const words = input.match(/\P{White_Space}+/gu);
  if (!words || words.length > 8) return false;
  let tokens = 0;
  for (const word of words) {
    const start = tokens;
    let inWord = false;
    for (const c of word.toLowerCase()) {
      const han = /[\u3400-\u4dbf\u4e00-\u9fff\u{20000}-\u{323af}]/u.test(c);
      const part = !han && /[\p{Alphabetic}\p{N}]/u.test(c);
      if (han || (part && !inWord)) tokens++;
      inWord = part;
    }
    if (tokens === start || tokens > 32) return false;
  }
  return true;
}

export function historyEventId(id: string) {
  return /^[1-9]\d{0,18}$/.test(id) && BigInt(id) <= 9223372036854775807n;
}

function indexValid(index: HistoryIndex): boolean {
  if (!fields(index, 6) || !historySources.includes(index.source) || !uuid(index.indexRef)
    || !Number.isSafeInteger(index.revision) || index.revision < 2 || index.revision > 258
    || !Number.isSafeInteger(index.indexed) || index.indexed < 0
    || !Number.isSafeInteger(index.excluded) || index.excluded < 0) return false;
  const total = index.indexed + index.excluded;
  const pages = index.revision - (index.state === "stale" ? 2 : 1);
  // A page can stop on its first row at the term limit, but the 8,192
  // record limit ends the 256th page even if more records remain.
  if (pages < 1 || pages > 256 || total > 8192 || total > pages * 32 || total < (pages - 1) * 32
    || (index.source === "objective" && (total !== 1 || pages !== 1))) return false;
  if (index.state === "partial") return total === pages * 32 && total < 8192;
  if (index.state === "limited") return pages > 1;
  return index.state === "ready" || index.state === "stale";
}

function validBatch(next: HistoryIndex | undefined, previous?: HistoryIndex) {
  if (!next || next.state === "stale") return false;
  if (!previous) return next.revision === 2;
  return previous.state === "partial" && previous.indexRef === next.indexRef
    && next.revision === previous.revision + 1
    && next.indexed >= previous.indexed && next.excluded >= previous.excluded;
}

function validHits(hits: HistoryHits, selected: HistoryBinding, snapshot: HistorySnapshot) {
  const index = snapshot.indexes.find((item) => sameHistoryIndex(item, selected));
  if (!index || !searchable(index) || !fields(hits, 5) || !sameHistoryIndex(hits, selected)
    || !Array.isArray(hits.entities) || hits.entities.length > Math.min(20, index.indexed)
    || new Set(hits.entities).size !== hits.entities.length || typeof hits.more !== "boolean"
    || (hits.more && (hits.entities.length !== 20 || index.indexed <= 20))) return false;
  return hits.entities.every((id) => typeof id === "string" && /^[a-zA-Z0-9._:-]{1,128}$/.test(id) && !restricted(id)
    && (hits.source !== "objective" || id === snapshot.runId)
    && (hits.source !== "events" || historyEventId(id)));
}

export function validHistoryReply(snapshot: HistorySnapshot, context: HistoryContext, command: HistoryCommand,
  before?: HistoryIndex): boolean {
  if (!fields(snapshot, 4) || snapshot.generation !== context.generation || snapshot.runId !== context.runId
    || !Array.isArray(snapshot.indexes) || snapshot.indexes.length > historySources.length
    || !snapshot.indexes.every(indexValid)
    || new Set(snapshot.indexes.map((i) => i.source)).size !== snapshot.indexes.length
    || new Set(snapshot.indexes.map((i) => i.indexRef)).size !== snapshot.indexes.length) return false;
  const find = (source: HistorySource) => snapshot.indexes.find((row) => row.source === source);
  const absent = (ref: string) => snapshot.indexes.every((row) => row.indexRef !== ref);
  if (command.type === "query") {
    const selected = command.indexes;
    return selected.length > 0 && selected.length <= historySources.length
      && new Set(selected.map((item) => item.source)).size === selected.length
      && Array.isArray(snapshot.results) && snapshot.results.length === selected.length
      && snapshot.results.every((hits, i) => validHits(hits, selected[i], snapshot));
  }
  if (snapshot.results !== null) return false;
  if (command.type === "status") return true;
  if (command.type === "start") {
    if (command.previous ? !sameHistoryIndex(before, command.previous) || !absent(command.previous.indexRef)
      || command.previous.source !== command.source : !!before) return false;
    return validBatch(find(command.source));
  }
  if (!before || !sameHistoryIndex(before, command.current)) return false;
  const next = find(command.current.source);
  if (command.type === "forget") return !next && absent(command.current.indexRef);
  return validBatch(next, before);
}

export async function historyRequest(context: HistoryContext, command: HistoryCommand, before?: HistoryIndex) {
  if (command.type === "query" && !allowedQuery(command.query)) throw "orch.error.invalidQuery";
  const { runId, generation } = context;
  const snapshot = await invoke<HistorySnapshot>("orchestration_history_search", { request: { runId, generation, command } });
  if (!validHistoryReply(snapshot, context, command, before)) throw new Error();
  return snapshot;
}
