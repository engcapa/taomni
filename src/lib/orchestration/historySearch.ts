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

export function searchable(index: HistoryIndex) {
  return index.state === "ready" || index.state === "limited";
}

export function allowedQuery(input: string) {
  const words = input.trim().split(/\s+/u);
  const bytes = new TextEncoder().encode(input);
  return words.length <= 8 && words.every((word) => /[\p{L}\p{N}]/u.test(word))
    && bytes.length <= 256 && !bytes.some((byte) => byte < 32 || byte === 127);
}

function indexValid(index: HistoryIndex): boolean {
  if (!fields(index, 6) || !historySources.includes(index.source) || !uuid(index.indexRef)
    || !Number.isSafeInteger(index.revision) || index.revision < 2 || index.revision > 258
    || !Number.isSafeInteger(index.indexed) || index.indexed < 0
    || !Number.isSafeInteger(index.excluded) || index.excluded < 0) return false;
  const total = index.indexed + index.excluded;
  const pages = index.revision - (index.state === "stale" ? 2 : 1);
  if (pages < 1 || total > 8192 || total > pages * 32 || total < (pages - 1) * 32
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
  return hits.entities.every((id) => typeof id === "string" && /^[a-zA-Z0-9._:-]{1,128}$/.test(id)
    && (hits.source !== "objective" || id === snapshot.runId)
    && (hits.source !== "events" || /^[1-9]\d{0,18}$/.test(id)));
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
  const { runId, generation } = context;
  const snapshot = await invoke<HistorySnapshot>("orchestration_history_search", { request: { runId, generation, command } });
  if (!validHistoryReply(snapshot, context, command, before)) throw new Error();
  return snapshot;
}
