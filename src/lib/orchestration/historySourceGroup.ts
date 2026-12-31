import { invoke } from "@tauri-apps/api/core";
import {
  sameIndex, sameRun, validComparisonSelection, verifiedId,
  type ComparisonContext, type ComparisonMember, type ComparisonRun, type ComparisonView,
} from "./historyComparison";
import {
  allowedQuery, historySources, sameHistoryIndex, searchable, validHistoryReply,
  type HistoryIndex, type HistorySource,
} from "./historySearch";
import { fields, time, uuid } from "./workerOperation";

export interface SourceChoice {
  run: ComparisonRun;
  source: HistorySource;
}

export interface SourceRequest {
  caller: ComparisonContext;
  query: string;
  selection: { projectId: string; anchor: HistoryIndex; entries: SourceChoice[] };
}

export interface SourceView extends ComparisonView {
  approvedCount: number;
  challenge: string | null;
  limit: 20;
}

type SourceAction =
  | { type: "previewSources"; selection: SourceRequest["selection"]; query: string }
  | { type: "approveSource"; review: string; members: ComparisonMember[]; target: ComparisonMember;
      challenge: string; confirmed: true; query: string }
  | { type: "checkSources"; review: string; members: ComparisonMember[]; projection: NonNullable<SourceView["results"]> };

export interface SourceCommand {
  type: "cross";
  subscriptionId: string;
  context: string;
  action: SourceAction;
}

// Match the narrow input grammar. Core also applies its local secret
// filter when validating the expression against each original index.
export function sourceWords(value: string) {
  if (typeof value !== "string" || value.trim() !== value || !allowedQuery(value)
    || !/^[\p{L}\p{N} ._-]+$/u.test(value)
    || /(^|[^a-z0-9])(?:gh[pousr]_|github_pat_|sk-|xox[baprs]-|AKIA|ASIA)[a-z0-9_-]{8,}/i.test(value)
    || /\b(?:bearer|basic) +[a-z0-9._-]{6,}/i.test(value)
    || /\beyJ[a-zA-Z0-9_-]{6,}\.[a-zA-Z0-9_-]{8,}\.[a-zA-Z0-9_-]{8,}/.test(value)) return false;
  let count = 0;
  let word = false;
  for (const c of value.toLowerCase()) {
    const han = /[\u3400-\u4dbf\u4e00-\u9fff\u{20000}-\u{323af}]/u.test(c);
    const token = !han && /[\p{L}\p{N}]/u.test(c);
    if (han || (token && !word)) count++;
    word = token;
  }
  return count > 0 && count <= 32;
}

function verifiedIndex(index: HistoryIndex, run: ComparisonRun, caller: ComparisonContext) {
  const context = { generation: caller.generation, runId: run.runId };
  return fields(index, 6) && searchable(index) && index.revision <= 257
    && validHistoryReply({ ...context, indexes: [index], results: null }, context, { type: "status" });
}

export function validSourceRequest({ caller, query, selection }: SourceRequest) {
  if (!sourceWords(query) || !fields(selection, 3) || !fields(caller, 4)
    || typeof selection.projectId !== "string" || !Array.isArray(selection.entries)) return false;
  const { anchor, entries, projectId } = selection;
  if (entries.length < 2 || entries.length > 4
    || !entries.every((v) => fields(v, 2) && fields(v.run, 3) && historySources.includes(v.source))
    || new Set(entries.map((v) => v.source)).size !== entries.length
    || !verifiedIndex(anchor, entries[0].run, caller)) return false;
  return validComparisonSelection({
    caller, query, anchor, selection: { projectId, source: entries[0].source, runs: entries.map((v) => v.run) },
  });
}

// Each source contributes one slot per pass, in order. A positive "more"
// requires at least one withheld record. The legacy per-run cap is unchanged.
function fair(groups: NonNullable<SourceView["results"]>) {
  const used = groups.map(() => 0);
  let left = 20;
  while (left) {
    const before = left;
    for (const [i, { hits }] of groups.entries()) {
      const known = hits.entities.length + (hits.more ? 1 : 0);
      if (left && used[i] < known) {
        used[i]++;
        left--;
      }
    }
    if (before === left) break;
  }
  return groups.every(({ hits }, i) => hits.entities.length === used[i]);
}

function verifiedGroups(view: SourceView) {
  if (!Array.isArray(view.results) || view.results.length !== view.members.length) return false;
  const ids = new Set<string>();
  for (const [i, group] of view.results.entries()) {
    const { run, index } = view.members[i];
    if (!fields(group, 2) || group.runId !== run.runId || !fields(group.hits, 5)) return false;
    const { hits } = group;
    if (!sameHistoryIndex(hits, index) || !Array.isArray(hits.entities)
      || hits.entities.length > Math.min(20, index.indexed) || typeof hits.more !== "boolean"
      || (hits.more && index.indexed <= hits.entities.length)) return false;
    for (const id of hits.entities) {
      if (typeof id !== "string" || !verifiedId(hits, id, run) || ids.has(id)) return false;
      ids.add(id);
    }
  }
  return ids.size <= 20 && fair(view.results);
}

function exact(request: SourceRequest, view: SourceView, check = false) {
  const { caller, selection: { entries, anchor } } = request;
  const now = Date.now();
  if (!fields(view, 10) || view.limit !== 20 || view.context !== caller.context
    || view.runId !== caller.runId || view.generation !== caller.generation || !uuid(view.review)
    || view.review === caller.context || !time(view.expiresAtMs)
    || view.expiresAtMs <= now || view.expiresAtMs > now + 60_000
    || !Array.isArray(view.members) || view.members.length !== entries.length
    || !Number.isSafeInteger(view.approvedCount) || view.approvedCount < 0
    || view.approvedCount > entries.length) return false;
  const complete = view.approvedCount === entries.length;
  if (check && !complete) return false;
  if (complete ? view.challenge !== null
    : !uuid(view.challenge) || view.challenge === caller.context || view.challenge === view.review) return false;
  const refs = new Set<string>([view.review, caller.context]);
  if (view.challenge) refs.add(view.challenge);
  for (const [i, item] of view.members.entries()) {
    const expected = entries[i];
    if (!fields(item, 2) || !fields(item.run, 3) || !sameRun(item.run, expected.run)
      || !verifiedIndex(item.index, expected.run, caller) || item.index.source !== expected.source
      || refs.has(item.index.indexRef) || (i === 0 && !sameIndex(anchor, item.index))) return false;
    refs.add(item.index.indexRef);
  }
  return complete && !check ? verifiedGroups(view) : view.results === null;
}

export function validSourceReply(request: SourceRequest, view: SourceView, phase: SourceAction["type"],
  before?: SourceView): boolean {
  const check = phase === "checkSources";
  if (!validSourceRequest(request) || !exact(request, view, check)) return false;
  if (phase === "previewSources") return before === undefined && view.approvedCount === 0;
  if (!before || !exact(request, before) || before.review !== view.review
    || before.expiresAtMs !== view.expiresAtMs
    || !view.members.every((item, i) => sameIndex(item.index, before.members[i].index))) return false;
  if (check) return !!before.results && view.approvedCount === before.approvedCount;
  return !before.results && view.approvedCount === before.approvedCount + 1 && before.challenge !== view.challenge;
}

function send(caller: ComparisonContext, action: SourceAction) {
  const { generation, runId, subscriptionId, context } = caller;
  const command: SourceCommand = { type: "cross", subscriptionId, context, action };
  return invoke<SourceView>("orchestration_history_search", { request: { generation, runId, command } });
}

export async function previewSources(request: SourceRequest) {
  if (!validSourceRequest(request)) throw new Error();
  const view = await send(request.caller, {
    type: "previewSources", selection: request.selection, query: request.query,
  });
  if (!validSourceReply(request, view, "previewSources")) throw new Error();
  return view;
}

// Burn the original challenge before invoking IPC. Late or missing receipts
// cannot restart a step, even if the renderer receives a repeated challenge.
export async function approveSource(request: SourceRequest, before: SourceView, spent: Set<string>) {
  if (!validSourceRequest(request) || !exact(request, before) || !before.challenge
    || spent.size !== before.approvedCount || spent.has(before.challenge)) throw new Error();
  const target = before.members[before.approvedCount];
  spent.add(before.challenge);
  const view = await send(request.caller, {
    type: "approveSource", review: before.review, members: before.members,
    challenge: before.challenge, query: request.query, target, confirmed: true,
  });
  if (!validSourceReply(request, view, "approveSource", before)
    || (view.challenge && spent.has(view.challenge))) throw new Error();
  return view;
}

export async function checkSources(request: SourceRequest, before: SourceView) {
  if (!validSourceRequest(request) || !exact(request, before) || !before.results) throw new Error();
  const view = await send(request.caller, {
    type: "checkSources", review: before.review, members: before.members, projection: before.results,
  });
  if (!validSourceReply(request, view, "checkSources", before)) throw new Error();
}
