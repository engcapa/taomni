import type { OrchestrationRun, OrchestrationTask } from "../../lib/orchestration/ipc";
import {
  historyBinding, sameHistoryIndex, searchable,
  type HistoryCommand, type HistoryContext, type HistoryIndex, type HistorySource,
} from "../../lib/orchestration/historySearch";
import type { ComparisonCommand } from "../../lib/orchestration/historyComparison";
import type { SourceCommand } from "../../lib/orchestration/historySourceGroup";
import { comparisonFixture, sampleComparisonIndexes } from "./orchestrationComparison";

interface State {
  generation: string;
  runs: OrchestrationRun[];
  tasks: OrchestrationTask[];
}

const views = new WeakMap<State, Map<string, HistoryIndex[]>>();
const changed = new WeakSet<State>();
const countsChanged = new WeakSet<State>();
let sequence = 0;

export async function indexFixture(args: Record<string, unknown>, state: State) {
  const params = new URLSearchParams(window.location.search);
  const { generation, runId, command } = args.request as HistoryContext & { command: HistoryCommand | ComparisonCommand | SourceCommand };
  const run = state.runs.find((entry) => entry.id === runId);
  if (params.get("fleetFixture") !== "history-index" || !run || generation !== state.generation) {
    throw new Error("orch.error.historyNotGranted");
  }
  const rows = views.get(state) ?? sampleComparisonIndexes(state);
  views.set(state, rows);
  if (command.type === "cross") return comparisonFixture(state, run, rows, command);
  const indexes = rows.get(runId) ?? [];
  rows.set(runId, indexes);
  const docs: Record<HistorySource, [string, string][]> = {
    objective: [[runId, run.objective]],
    tasks: state.tasks.filter((entry) => entry.runId === runId).map((entry) => [entry.id, entry.title + " " + entry.state]),
    sessions: [["session-141", "Claude v1"]],
    events: Array.from({ length: 65 }, (_, i) => [String(100 + i), "task.created"]),
  };
  const get = (source: HistorySource) => indexes.find((entry) => entry.source === source);
  function stale(): never {
    throw "orch.error.historyIndexChanged";
  }
  const response = () => ({ generation, runId, indexes: indexes.map((item) => ({ ...item })), results: null });
  if (command.type === "status") return response();
  if (command.type === "query") {
    if (params.get("historyChanges") && !changed.has(state)) {
      changed.add(state);
      const first = get(command.indexes[0].source);
      if (first) {
        first.state = "stale";
        first.revision++;
      }
      stale();
    }
    const snapshot = response();
    if (params.get("historyCounts") === "1" && command.indexes.length === 2 && !countsChanged.has(state)) {
      // Contradict only the second source in this response. The fixture's
      // original index remains intact for explicit status and reselection.
      const last = snapshot.indexes.find((row) => row.source === command.indexes[1].source);
      if (last) {
        last.excluded++;
        countsChanged.add(state);
      }
    }
    return {
      ...snapshot,
      results: command.indexes.map((entry) => {
        const source = get(entry.source);
        if (!source || !searchable(source) || !sameHistoryIndex(source, entry)) stale();
        const words = command.query.trim().toLowerCase().split(/\s+/);
        const hits = docs[entry.source].filter(([, text]) => words.every((word) => text.toLowerCase().includes(word)))
          .map(([id]) => id).reverse();
        return { ...entry, entities: hits.slice(0, 20), more: hits.length > 20 };
      }),
    };
  }
  if (command.type === "start") {
    const previous = get(command.source);
    if (!command.confirmed || (command.previous ? !sameHistoryIndex(previous, command.previous) : !!previous)) stale();
    if (previous) indexes.splice(indexes.indexOf(previous), 1);
    const total = docs[command.source].length;
    const index: HistoryIndex = {
      source: command.source, indexRef: "12345678-0000-4000-8000-" + String(++sequence).padStart(12, "0"),
      state: total > 32 ? "partial" : "ready", revision: 2, indexed: Math.min(total, 32), excluded: 0,
    };
    indexes.push(index);
    return response();
  }
  const current = get(command.current.source);
  if (!current || !sameHistoryIndex(current, command.current)) stale();
  if (command.type === "forget") {
    if (!command.confirmed) stale();
    indexes.splice(indexes.indexOf(current), 1);
    return response();
  }
  if (current.state !== "partial") stale();
  const expected = historyBinding(current);
  if (current.revision === 2 && params.get("historyDelay")) await new Promise((resolve) => setTimeout(resolve, 2200));
  if (!sameHistoryIndex(get(current.source), expected)) stale();
  current.revision++;
  current.indexed = Math.min(current.indexed + 32, docs[current.source].length);
  if (current.indexed === docs[current.source].length) current.state = "ready";
  return response();
}
