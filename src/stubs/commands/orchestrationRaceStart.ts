// In-memory browser fixture only. A task registration is neither a Git
// operation nor an acknowledgement from a real model provider.
import type { OrchestrationSubscriptionSnapshot as Snapshot, OrchestrationTask } from "../../lib/orchestration/ipc";
import type { StubState } from "./orchestrationSeed";

const recorded = new WeakMap<StubState, OrchestrationTask[]>();
const project = "/qa/projects/race-start";
const scenario = () => new URLSearchParams(location.search).get("fleetFixture");

export function withRaceStart(state: StubState, snapshot: Snapshot): Snapshot {
  const fixture = scenario();
  if (fixture !== "race-start" && fixture !== "run-tools") return snapshot;
  const tasks = snapshot.tasks.map((row) => row.id === "T-141" ? { ...row, planOnly: false } : row);
  const runs = fixture === "race-start" ? snapshot.runs.map((run) =>
    run.id === state.runs[0].id ? { ...run, projectId: project } : run) : snapshot.runs;
  const capabilities = new Set([...(snapshot.capabilities ?? []), "run.tools", "race.create"]);
  return { ...snapshot, runs, windowLabel: "main", capabilities: [...capabilities], tasks: [...tasks, ...(recorded.get(state) ?? [])] };
}

export function raceStartFixture(state: StubState, params: Record<string, unknown>, requestId: string) {
  if (scenario() !== "race-start") return;
  const run = state.runs[0];
  const task = state.tasks[0];
  const { models, perModelBudgetNano } = params;
  if (Object.keys(params).length !== 10 || params.generation !== state.generation || params.sourceTaskId !== task.id
    || params.sourceRevision !== task.revision || params.humanConfirmed !== true || params.runId !== run.id
    || params.repoRoot !== project || params.baseRef !== (task.baseCommit ?? run.baseRef)
    || params.objective !== run.objective || !Array.isArray(models) || models.length < 2 || models.length > 3
    || models.some((item) => typeof item !== "string" || !item.trim() || item !== item.trim())
    || typeof perModelBudgetNano !== "string" || !/^[1-9][0-9]*$/.test(perModelBudgetNano)) {
    return { ok: false, requestId, error: { code: "INVALID_INPUT", retryable: false, messageKey: "orch.error.invalidRunInput" } };
  }
  const raceId = "race-" + state.seq.toString(16).padStart(32, "0");
  const contestants = models.map((inputModel: string, index) => ({
    inputModel, budgetLimitNano: perModelBudgetNano, taskId: "task-" + state.seq.toString(16).padStart(31, "0") + index,
  }));
  const tasks = contestants.map(({ taskId }, index): OrchestrationTask => ({
    id: taskId, title: "Contestant " + (index + 1), agentId: "Preview", branch: "fixture",
    runId: run.id, createdAtMs: Date.now(), updatedAtMs: Date.now(), attemptCount: 0, retryFailureStreak: 0,
    revision: "1", openRaceId: raceId, requestedScope: ["worktree:read", "worktree:write"], planOnly: false,
    activeDispatchId: null, slotHeld: false, dispatchState: null, state: "ready", uiKind: "work",
  }));
  recorded.set(state, [...(recorded.get(state) ?? []), ...tasks]);
  const conflict = new URLSearchParams(location.search).get("raceStartReceipt") === "conflict";
  const result = { raceId, runId: run.id, sourceTaskId: task.id, sourceRevision: task.revision, contestants };
  return { ok: true, requestId, seq: String(state.seq), result: conflict ? { ...result, sourceRevision: "42" } : result };
}
