// Isolated renderer fixtures. No repository, provider or native process.
import type { OrchestrationSubscriptionSnapshot, OrchestrationTask } from "../../lib/orchestration/ipc";
import type { StubState } from "./orchestrationSeed";

const enabled = () => new URLSearchParams(location.search).get("fleetFixture") === "race-select";
const settled = new WeakMap<StubState, { winner: string; selectedAtMs: number; eventSeq: string }>();
const raceId = "race-preview-01";
const runId = "run-billing-1";
let subscription = 0;

function contestants(state: StubState): OrchestrationTask[] {
  const createdAtMs = state.runs[0].createdAtMs + 100;
  const selection = settled.get(state);
  return ["cedar", "maple", "willow"].map((model, index) => {
    const done = index !== 2;
    return {
      id: "T-20" + (index + 1), title: "[Race " + model + "] Compare callbacks",
      agentId: index === 0 ? "Codex" : "Claude Code", branch: "race/preview/" + model,
      runId, createdAtMs, updatedAtMs: createdAtMs + 200, attemptCount: 1, retryFailureStreak: 0, revision: "3",
      requestedScope: ["worktree:read", "worktree:write"], planOnly: false,
      openRaceId: selection ? null : raceId,
      ...(selection?.winner === "T-20" + (index + 1) ? { raceSelection: {
        raceId, dispatchId: "disp-" + model, selectedAtMs: selection.selectedAtMs, eventSeq: selection.eventSeq,
        contestantCount: 3, preservedLosingWorktreeCount: 2,
      }, raceArtifact: {
        generation: state.generation, runId, taskId: selection.winner, raceId,
        dispatchId: "disp-" + model, eventSeq: selection.eventSeq, status: index === 0 ? "partial" : "complete",
      } } : {}),
      ...(!settled.has(state) && done ? { raceDispatchId: "disp-" + model } : {}),
      activeDispatchId: null, slotHeld: false, dispatchState: null,
      state: done ? "completed" : "failed", uiKind: done ? "done" : "work",
    };
  });
}

export function withRaceFixture(state: StubState, snapshot: OrchestrationSubscriptionSnapshot) {
  if (!enabled()) return snapshot;
  return {
    ...snapshot, windowLabel: "main", capabilities: ["run.tools", "race.select", "race.compareArtifact", "race.reviewBranch", "race.inspectFiles", "race.previewCommit"],
    subscriptionId: "sub-" + (++subscription).toString(16).padStart(32, "0"),
    tasks: [...snapshot.tasks, ...contestants(state)],
  };
}

export function raceFixture(state: StubState, params: Record<string, unknown>, requestId: string) {
  const winner = enabled() && contestants(state).find((task) => task.id === params.winnerTaskId);
  if (!winner || !winner.raceDispatchId || winner.state !== "completed" || winner.openRaceId !== raceId
    || winner.raceDispatchId !== params.expectedDispatchId || params.generation !== state.generation
    || params.raceId !== raceId || params.runId !== runId || Object.keys(params).length !== 5) {
    return { ok: false, requestId, error: { code: "CONFLICT", retryable: false, messageKey: "orch.error.previewStale" } };
  }
  settled.set(state, { winner: winner.id, selectedAtMs: Math.max(Date.now(), winner.updatedAtMs), eventSeq: String(state.seq) });
  const conflict = new URLSearchParams(location.search).get("raceReceipt") === "conflict";
  return { ok: true, requestId, seq: String(state.seq), result: {
    raceId, winnerTaskId: winner.id, winnerDispatchId: conflict ? "disp-other" : winner.raceDispatchId,
    preservedLosingWorktrees: ["/qa-private/unselected-A", "/qa-private/unselected-B"],
  } };
}

export function compareRaceFixture(state: StubState, args: Record<string, unknown>) {
  const request = args.request as { generation: string; runId: string; command: {
    type: string; againstRunBase?: string; previewCommit?: boolean; target: { taskId: string; raceId: string; dispatchId: string; revision: string; subscriptionId: string; eventSeq: string };
  } };
  const winner = settled.get(state);
  const target = request.command.target;
  if (!enabled() || !winner || winner.winner !== "T-202" || request.generation !== state.generation || request.runId !== runId
    || target.subscriptionId !== "sub-" + subscription.toString(16).padStart(32, "0") || target.revision !== "3"
    || target.raceId !== raceId || target.taskId !== winner.winner || target.eventSeq !== winner.eventSeq
    || target.dispatchId !== "disp-maple") throw new Error("unverified");
  const base = request.command.againstRunBase;
  if (base !== undefined && base !== "main") throw new Error("unverified");
  const inspect = request.command.type === "inspectWinnerFiles";
  if (new URLSearchParams(location.search).get("raceFiles") === "text") {
    const preview = request.command.previewCommit;
    if ((inspect && !base) || (preview && !inspect)) throw new Error("unverified");
    return { ...target, ...(base && { againstRunBase: base, branchReview: {
      atBase: true, branchPaths: 0, overlappingWinnerPaths: 0,
    } }), status: preview ? "planned" : inspect ? "inspected" : "compared", generation: state.generation, runId,
      ...(preview && { candidate: {
        reference: "refs/taomni/candidates/T-202/disp-maple",
        parent: "a".repeat(40), tree: "b".repeat(40), object: "d42750e5d8f4da0d204a5a199dc2b7da187f3743",
        timestamp: 1700000000, author: "Taomni review <candidate@taomni.invalid>", subject: "Review saved race winner",
      } }),
      changes: { added: 1, deleted: 1, modified: 1, modeOnly: 0, typeChanged: 0, special: 0 },
      ...(inspect && { files: [
        { path: "src/callback.ts", before: "submit();", after: "await submit();" },
        { path: "docs/notes.md", before: null, after: "" },
        { path: "src/unused.ts", before: "export {};", after: null },
      ] }) };
  }
  if (inspect) throw new Error("unverified");
  return { ...target, ...(base && { againstRunBase: base, branchReview: {
    atBase: false, branchPaths: 4, overlappingWinnerPaths: 2,
  } }), status: "compared", generation: state.generation, runId,
    changes: { added: 2, deleted: 1, modified: 3, modeOnly: 1, typeChanged: 1, special: 1 } };
}
