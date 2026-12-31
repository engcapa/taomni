// Browser-only fictional indexes. No FTS or permission evidence comes from this fixture.
import { comparisonRun, sameIndex, sameRun } from "../../lib/orchestration/historyComparison";
import { historyBinding, searchable, type HistoryIndex } from "../../lib/orchestration/historySearch";
import type { SourceCommand, SourceView } from "../../lib/orchestration/historySourceGroup";
import type { OrchestrationRun } from "../../lib/orchestration/ipc";

export interface GroupSession {
  group?: { view: SourceView; query: string; checks: number };
  invalidated?: boolean;
}

export const sourceMode = () => new URLSearchParams(location.search).get("historySources");
const equal = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

function stale(): never {
  throw "orch.error.historyIndexChanged";
}

function sample(view: SourceView, query: string) {
  const groups = view.members.map(({ run, index }) => {
    const n = Number(run.runId.slice(-2));
    const prefix = "10000000000040008000" + String(n).padStart(12, "0");
    if (!["payment", "trail 账册"].includes(query.toLowerCase())) return [];
    if (index.source === "events") {
      return Array.from({ length: Math.min(21, index.indexed) }, (_, i) => String(n * 100 + 21 - i));
    }
    if (n === 3 || !index.indexed) return [];
    if (index.source === "objective") return [run.runId];
    return [(index.source === "sessions" ? "sess-disp-" : "task-") + prefix];
  });
  const output = groups.map((): string[] => []);
  let left = 20;
  for (let at = 0; left && at < 20; at++) {
    groups.forEach((group, i) => {
      if (left && group[at]) {
        output[i].push(group[at]);
        left--;
      }
    });
  }
  return view.members.map(({ run, index }, i) => ({
    runId: run.runId,
    hits: { ...historyBinding(index), entities: output[i], more: output[i].length < groups[i].length },
  }));
}

export async function groupedSources(
  session: GroupSession, state: { generation: string; runs: OrchestrationRun[] },
  anchor: OrchestrationRun, rows: Map<string, HistoryIndex[]>, context: string, action: SourceCommand["action"],
) {
  const mode = sourceMode();
  if (!mode) stale();
  if (action.type === "previewSources") {
    session.group = undefined;
    const { projectId, entries } = action.selection;
    if (projectId !== anchor.projectId || entries.length < 2 || entries.length > 4
      || entries[0].run.runId !== anchor.id || new Set(entries.map((o) => o.run.runId)).size !== entries.length
      || new Set(entries.map((o) => o.source)).size !== entries.length) stale();
    const members = entries.map(({ run, source }) => {
      const match = state.runs.find((r) => r.id === run.runId && r.projectId === projectId);
      const index = rows.get(run.runId)?.find((r) => r.source === source);
      if (!match || !sameRun(comparisonRun(match), run) || !index || !searchable(index)) stale();
      return { run: { ...run }, index: { ...index } };
    });
    if (!sameIndex(action.selection.anchor, members[0].index)) stale();
    const view: SourceView = {
      generation: state.generation, runId: anchor.id, context, review: crypto.randomUUID(),
      expiresAtMs: Date.now() + 60_000, members, approvedCount: 0, limit: 20,
      challenge: crypto.randomUUID(), results: null,
    };
    session.group = { view, query: action.query, checks: 0 };
    return structuredClone(view);
  }
  const active = session.group;
  if (!active) stale();
  const { view, query } = active;
  if (view.context !== context || view.review !== action.review || view.runId !== anchor.id
    || view.expiresAtMs <= Date.now() || !equal(view.members, action.members)
    || !view.members.every(({ run, index }) => rows.get(run.runId)?.some((r) => sameIndex(r, index)))) stale();
  if (action.type === "checkSources") {
    active.checks++;
    if (!view.results || !equal(action.projection, view.results)
      || mode === "lost" || (mode === "revoked" && active.checks > 1)) stale();
    return { ...structuredClone(view), results: null };
  }
  if (!view.challenge || !action.confirmed || action.challenge !== view.challenge || query !== action.query
    || !equal(view.members[view.approvedCount], action.target)) stale();
  view.approvedCount++;
  if (view.approvedCount < view.members.length) {
    view.challenge = crypto.randomUUID();
    return structuredClone(view);
  }
  view.challenge = null;
  view.results = sample(view, query);
  if (mode === "delay") await new Promise((resolve) => setTimeout(resolve, 2500));
  const result = structuredClone(view);
  if (mode === "swapped" && !session.invalidated) {
    result.results?.reverse();
    session.invalidated = true;
  }
  return result;
}
