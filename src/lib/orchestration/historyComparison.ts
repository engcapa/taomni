import { invoke } from "@tauri-apps/api/core";
import type { OrchestrationRun } from "./ipc";
import {
  allowedQuery, historyBinding, historySources, sameHistoryIndex, searchable, validHistoryReply,
  type HistoryContext, type HistoryHits, type HistoryIndex, type HistorySource,
} from "./historySearch";
import { fields, time, uuid } from "./workerOperation";

export interface ComparisonRun {
  runId: string;
  createdAtMs: number;
  state: "active" | "settled";
}
export interface ComparisonSelection {
  projectId: string;
  source: HistorySource;
  runs: ComparisonRun[];
}
export interface ComparisonContext extends HistoryContext {
  subscriptionId: string;
  context: string;
}
export interface ComparisonMember {
  run: ComparisonRun;
  index: HistoryIndex;
}
interface MatchGroup {
  runId: string;
  hits: HistoryHits;
}
export interface ComparisonView extends HistoryContext {
  context: string;
  review: string;
  expiresAtMs: number;
  members: ComparisonMember[];
  results: MatchGroup[] | null;
}
export interface ComparisonRequest {
  caller: ComparisonContext;
  query: string;
  selection: ComparisonSelection;
  anchor: HistoryIndex;
}

type Ask =
  | { type: "preview"; selection: ComparisonSelection; query: string }
  | { type: "search"; review: string; members: ComparisonMember[]; query: string; confirmed: true }
  | { type: "check"; review: string; members: ComparisonMember[] }
  | { type: "clear" };

export interface ComparisonCommand {
  type: "cross";
  subscriptionId: string;
  context: string;
  action: Ask;
}

function generated(id: unknown, prefix: string) {
  return typeof id === "string" && id.startsWith(prefix)
    && /^[a-f0-9]{12}4[a-f0-9]{3}[89ab][a-f0-9]{15}$/.test(id.slice(prefix.length));
}

export function comparisonRun(run: OrchestrationRun): ComparisonRun | undefined {
  if ((run.state !== "active" && run.state !== "settled") || !generated(run.id, "run-")
    || !time(run.createdAtMs) || !run.projectId.trim() || run.projectId !== run.projectId.trim()) return;
  return { runId: run.id, state: run.state, createdAtMs: run.createdAtMs };
}

export function sameRun(a: ComparisonRun | undefined, b: ComparisonRun) {
  return !!a && a.runId === b.runId && a.createdAtMs === b.createdAtMs && a.state === b.state;
}

export function sameIndex(a: HistoryIndex, b: HistoryIndex) {
  return sameHistoryIndex(a, b) && a.state === b.state && a.indexed === b.indexed && a.excluded === b.excluded;
}

export function validComparisonSelection(request: ComparisonRequest) {
  const { caller, selection, anchor, query } = request;
  return uuid(caller.context) && !!caller.subscriptionId && !!caller.generation
    && !!selection.projectId.trim() && selection.projectId.trim() === selection.projectId
    && new TextEncoder().encode(selection.projectId).length <= 512
    && allowedQuery(query) && historySources.includes(selection.source)
    && anchor.source === selection.source && searchable(anchor)
    && selection.runs.length >= 2 && selection.runs.length <= 4
    && selection.runs[0].runId === caller.runId
    && new Set(selection.runs.map((run) => run.runId)).size === selection.runs.length
    && selection.runs.every((run) => fields(run, 3) && generated(run.runId, "run-")
      && time(run.createdAtMs) && (run.state === "active" || run.state === "settled"));
}

export function verifiedId(hit: HistoryHits, id: string, run: ComparisonRun) {
  switch (hit.source) {
    case "objective": return id === run.runId;
    case "tasks": return generated(id, "task-");
    case "sessions": return generated(id, "sess-disp-");
    case "events": return /^[1-9]\d{0,18}$/.test(id) && BigInt(id) <= 9223372036854775807n;
    default: return false;
  }
}

// Validate an entire ordered response before publishing any member. Only
// the first read contains hits. A visibility check must never repeat them.
export function validComparison(view: ComparisonView, request: ComparisonRequest,
  phase: "preview" | "search" | "check", before?: ComparisonView): boolean {
  if (phase !== "preview" && (!before || !validComparison(before, request, "preview"))) return false;
  const { caller, selection, anchor } = request;
  const read = phase === "search";
  const now = Date.now();
  if (!validComparisonSelection(request) || !fields(view, 7)
    || view.generation !== caller.generation || view.runId !== caller.runId
    || view.context !== caller.context || !uuid(view.review) || view.review === caller.context
    || !time(view.expiresAtMs) || view.expiresAtMs <= now || view.expiresAtMs > now + 60_000
    || !Array.isArray(view.members) || view.members.length !== selection.runs.length
    || (phase === "preview" ? !!before : !before || before.review !== view.review
      || before.context !== caller.context || before.generation !== caller.generation
      || before.runId !== caller.runId || before.expiresAtMs !== view.expiresAtMs
      || before.members.length !== view.members.length)
    || (read ? !Array.isArray(view.results) || view.results.length !== view.members.length : view.results !== null)) {
    return false;
  }
  const indexes = new Set<string>();
  const seen = new Set<string>();
  for (const [i, member] of view.members.entries()) {
    const expected = selection.runs[i];
    if (!fields(member, 2) || !fields(member.run, 3) || !sameRun(member.run, expected)
      || !fields(member.index, 6) || member.index.source !== selection.source || !searchable(member.index)
      || indexes.has(member.index.indexRef) || (!i && !sameIndex(member.index, anchor))
      || (before && (!sameRun(before.members[i]?.run, expected) || !sameIndex(member.index, before.members[i].index)))) {
      return false;
    }
    indexes.add(member.index.indexRef);
    const context = { runId: expected.runId, generation: caller.generation };
    const row = view.results?.[i];
    if (read && (!row || !fields(row, 2) || row.runId !== expected.runId)) return false;
    if (!validHistoryReply({
      ...context, indexes: [member.index], results: row ? [row.hits] : null,
    }, context, row ? { type: "query", indexes: [historyBinding(member.index)], query: request.query }
      : { type: "status" })) return false;
    if (!row) continue;
    for (const id of row.hits.entities) {
      if (!verifiedId(row.hits, id, member.run) || seen.has(id)) return false;
      seen.add(id);
    }
  }
  return true;
}

function send<T>(caller: ComparisonContext, action: Ask) {
  const { generation, runId, subscriptionId, context } = caller;
  const command: ComparisonCommand = { type: "cross", subscriptionId, context, action };
  return invoke<T>("orchestration_history_search", { request: { generation, runId, command } });
}

export async function clearComparison(caller: ComparisonContext) {
  const result = await send<{ context: string; cleared: true }>(caller, { type: "clear" });
  if (!fields(result, 2) || result.context !== caller.context || result.cleared !== true) throw new Error();
}

export async function previewComparison(request: ComparisonRequest) {
  if (!validComparisonSelection(request)) throw new Error();
  const result = await send<ComparisonView>(request.caller, {
    type: "preview", selection: request.selection, query: request.query,
  });
  if (!validComparison(result, request, "preview")) throw new Error();
  return result;
}

export async function searchComparison(request: ComparisonRequest, before: ComparisonView) {
  if (!validComparison(before, request, "preview")) throw new Error();
  const result = await send<ComparisonView>(request.caller, {
    type: "search", review: before.review, members: before.members, query: request.query, confirmed: true,
  });
  if (!validComparison(result, request, "search", before)) throw new Error();
  return result;
}

export async function checkComparison(request: ComparisonRequest, before: ComparisonView) {
  if (!validComparison(before, request, "preview")) throw new Error();
  const result = await send<ComparisonView>(request.caller, {
    type: "check", review: before.review, members: before.members,
  });
  if (!validComparison(result, request, "check", before)) throw new Error();
}
