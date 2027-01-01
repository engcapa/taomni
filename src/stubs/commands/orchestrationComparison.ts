// Synthetic browser-only indexes. Real authorizations are exercised in Core.
import type { SourceCommand } from "../../lib/orchestration/historySourceGroup";
import { groupedSources, sourceMode, type GroupSession } from "./orchestrationSourceGroup";
import type { OrchestrationRun, OrchestrationSubscriptionSnapshot, OrchestrationTask } from "../../lib/orchestration/ipc";
import {
  comparisonRun, sameRun, type ComparisonCommand, type ComparisonView,
} from "../../lib/orchestration/historyComparison";
import { historyBinding, historySources, sameHistoryIndex, searchable,
  type HistoryIndex, type HistorySource } from "../../lib/orchestration/historySearch";

interface State {
  generation: string;
  runs: OrchestrationRun[];
  tasks: OrchestrationTask[];
}
interface Session extends GroupSession {
  subscription: string;
  view?: ComparisonView;
  query?: string;
  sent?: boolean;
  checks?: number;
  injected?: boolean;
}
const states = new WeakMap<State, Session>();
const mode = () => new URLSearchParams(location.search).get("historyCompare") ?? sourceMode();
const reference = (n: number) => "10000000000040008000" + String(n).padStart(12, "0");
const name = (n: number) => "run-" + reference(n);
const indexRef = (n: number) => "bcb56337-7523-439a-81bc-" + String(n).padStart(12, "0");

export function prepareComparisonFixture(state: State) {
  if (!mode() || state.runs.some((r) => r.id === name(1))) return;
  const first = state.runs.find((r) => r.id === "run-billing-1");
  if (!first) return;
  const numbers = sourceMode() === "many" ? Array.from({ length: 18 }, (_, i) => i + 1) : [1, 2, 3, 4, 5, 6];
  state.runs = numbers.map((n): OrchestrationRun => ({
    ...first,
    id: name(n),
    projectId: n === 5 ? "different-project" : first.projectId,
    state: n === 2 ? "settled" : n === 6 ? "frozen" : "active",
    createdAtMs: first.createdAtMs - n * 10_000,
    objective: n === 3 ? "Check deployment" : first.objective,
  }));
  state.tasks = state.tasks.filter((task) => task.runId === first.id)
    .map((task) => ({ ...task, runId: name(1) }));
  if (new URLSearchParams(location.search).has("historyTask")) {
    const run = state.runs[1];
    state.tasks.push({
      id: "task-" + reference(2), runId: run.id, title: "Verify payment report", agentId: "Codex",
      branch: "task/report", state: "completed", uiKind: "done", attemptCount: 1, retryFailureStreak: 0,
      revision: "1", createdAtMs: run.createdAtMs + 1000, updatedAtMs: run.createdAtMs + 2000,
    });
  }
}

export function subscribeComparisonFixture(state: State, snapshot: OrchestrationSubscriptionSnapshot) {
  if (!mode()) return;
  snapshot.capabilities = [...(snapshot.capabilities ?? []), "history.compare"];
  if (sourceMode()) snapshot.capabilities.push("history.sources");
  states.set(state, { subscription: snapshot.subscriptionId });
}

export function sampleComparisonIndexes(state: State) {
  const indexes = new Map<string, HistoryIndex[]>();
  if (!states.has(state)) return indexes;
  state.runs.forEach((run, i) => {
    const entries = historySources.map((source, n): HistoryIndex => {
      const events = source === "events";
      return {
        indexRef: indexRef((i + 1) * 10 + n), source,
        revision: events ? 3 : 2, state: events && i === 1 ? "limited" : "ready",
        indexed: events ? 42 : source === "tasks" ? 3 : 1,
        excluded: events && i === 1 ? 2 : 0,
      };
    });
    indexes.set(run.id, mode() === "missing" && i === 3 ? [] : entries);
  });
  return indexes;
}

function sampleHits(source: HistorySource, runId: string, q: string): string[] {
  const n = Number(runId.slice(-2));
  if (source === "events") return q === "task" ? Array.from({ length: 21 }, (_, i) => String(100 * n + i)) : [];
  if (source === "sessions") return q === "claude" ? ["sess-disp-" + reference(n)] : [];
  if (q !== "payment" || n === 3) return [];
  return [source === "objective" ? runId : "task-" + reference(n)];
}

function stale(): never {
  throw "orch.error.historyIndexChanged";
}

export async function comparisonFixture(state: State, anchor: OrchestrationRun,
  rows: Map<string, HistoryIndex[]>, command: ComparisonCommand | SourceCommand) {
  const current = states.get(state);
  const { context, action } = command;
  if (!current || current.subscription !== command.subscriptionId) stale();
  if (action.type === "clear") {
    if (current.group?.view.context === context) current.group = undefined;
    if (current.view?.context === context) {
      current.view = undefined;
      current.query = undefined;
    }
    return { context, cleared: true };
  }
  if (action.type === "previewSources" || action.type === "approveSource" || action.type === "checkSources") {
    if (action.type === "previewSources") {
      current.view = undefined;
      current.query = undefined;
    }
    return groupedSources(current, state, anchor, rows, context, action);
  }
  if (action.type === "preview") {
    current.group = undefined;
    const { projectId, source, runs } = action.selection;
    if (projectId !== anchor.projectId || runs.length < 2 || runs.length > 4 || runs[0].runId !== anchor.id) stale();
    const members = runs.map((run) => {
      const record = state.runs.find((r) => r.id === run.runId && r.projectId === projectId);
      const index = rows.get(run.runId)?.find((i) => i.source === source);
      if (!record || !sameRun(comparisonRun(record), run) || !index || !searchable(index)) stale();
      return { run: { ...run }, index: { ...index } };
    });
    current.query = action.query;
    current.sent = false;
    current.checks = 0;
    current.view = { generation: state.generation, runId: anchor.id, context, review: crypto.randomUUID(),
      members, expiresAtMs: Date.now() + 60_000, results: null };
    return structuredClone(current.view);
  }
  const view = current.view;
  const query = current.query;
  if (!view || !query || view.context !== context || view.runId !== anchor.id || action.review !== view.review
    || view.expiresAtMs <= Date.now() || JSON.stringify(action.members) !== JSON.stringify(view.members)
    || !view.members.every(({ run, index }) => rows.get(run.runId)?.some((row) => sameHistoryIndex(row, index)))) stale();
  if (action.type === "check") {
    if (!current.sent) stale();
    current.checks = (current.checks ?? 0) + 1;
    if (mode() === "revoked" && current.checks > 1) stale();
    if (mode() === "lost") stale();
    return structuredClone(view);
  }
  if (!action.confirmed || current.sent || action.query !== query) stale();
  current.sent = true;
  if (mode() === "delay") await new Promise((resolve) => setTimeout(resolve, 2500));
  const results = view.members.map(({ run, index }) => {
    const values = sampleHits(index.source, run.runId, query.trim().toLowerCase());
    return { runId: run.runId, hits: { ...historyBinding(index), entities: values.slice(0, 20), more: values.length > 20 } };
  });
  if (mode() === "swapped" && !current.injected) {
    results.reverse();
    current.injected = true;
  }
  return { ...structuredClone(view), results };
}
