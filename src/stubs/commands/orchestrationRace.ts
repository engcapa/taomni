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
  const branchResult = fixtureBranchResult();
  return {
    ...snapshot, windowLabel: "main", capabilities: [
      "run.tools", "race.select", "race.compareArtifact", "race.reviewBranch", "race.inspectFiles", "race.previewCommit", "race.saveCommit",
      ...(branchResult ? ["race.checkBranchResult"] : []),
    ],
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

const candidate = {
  reference: "refs/taomni/candidates/T-202/disp-maple",
  parent: "a".repeat(40), tree: "b".repeat(40), object: "d42750e5d8f4da0d204a5a199dc2b7da187f3743",
  timestamp: 1700000000, author: "Taomni review <candidate@taomni.invalid>", subject: "Review saved race winner",
};
const tickets = new WeakMap<StubState, { review: string; expiresAtMs: number; subscriptionId: string; recovery: boolean }>();
const pendingSave = new WeakSet<StubState>();
const clearedSave = new WeakSet<StubState>();
const saved = new WeakSet<StubState>();
const movedBranches = new WeakSet<StubState>();

function fixtureBranchResult() {
  const mode = new URLSearchParams(location.search).get("raceBranchResult");
  switch (mode) {
    case "matches": return "branchMatchesSaved";
    case "original": return "branchAtOriginalBase";
    case "elsewhere": return "branchElsewhere";
    case "uncertain": return "uncertain";
  }
}

export function compareRaceFixture(state: StubState, args: Record<string, unknown>) {
  const request = args.request as { generation: string; runId: string; command: {
    object?: string; review?: string; confirmed?: boolean;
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
  const options = new URLSearchParams(location.search);
  if (options.get("raceBranch") === "movesOnRecheck" && saved.has(state)
    && request.command.type === "compareWinner" && base) movedBranches.add(state);
  const moved = movedBranches.has(state);
  if (!inspect && request.command.type !== "compareWinner") {
    if (options.get("raceFiles") !== "text" || !base || Object.keys(target).length !== 6) throw new Error("unverified");
    const { type, object, review, confirmed } = request.command;
    const count = Object.keys(request.command).length;
    const uncertain = options.get("raceCommit") === "uncertain";
    const recoverable = options.get("raceCommit") === "recoverable";
    const recovering = type === "reviewWinnerRecovery" || type === "confirmWinnerRecovery";
    const reply = { ...target, generation: state.generation, runId, againstRunBase: base, candidate, branchUse: "free" };
    if (type === "checkWinnerCommit" && count === 3) {
      return { ...reply, status: saved.has(state) ? "saved" : pendingSave.has(state)
        ? (moved ? "uncertain" : "recoveryAvailable") : "absent",
        branchUse: saved.has(state) && uncertain ? "inUse" : "free" };
    }
    if (type === "checkWinnerBranchResult") {
      const status = fixtureBranchResult();
      if (count !== 3 || !status || !saved.has(state)) throw new Error("unverified");
      return { ...reply, status };
    }
    if (moved || saved.has(state) || object !== candidate.object || pendingSave.has(state) !== recovering) throw new Error("unverified");
    if ((type === "reviewWinnerCommit" || type === "reviewWinnerRecovery") && count === 4) {
      const review = crypto.randomUUID();
      const expiresAtMs = Date.now() + 60_000;
      tickets.set(state, { review, expiresAtMs, subscriptionId: target.subscriptionId, recovery: recovering });
      return { ...reply, status: recovering ? "recoveryReady" : "ready", review, expiresAtMs };
    }
    const ticket = tickets.get(state);
    if ((type !== "saveWinnerCommit" && type !== "confirmWinnerRecovery") || count !== 6 || confirmed !== true
      || !ticket || ticket.recovery !== recovering || review !== ticket.review || Date.now() >= ticket.expiresAtMs
      || target.subscriptionId !== ticket.subscriptionId) throw new Error("unverified");
    tickets.delete(state);
    if (recovering) {
      pendingSave.delete(state);
      clearedSave.add(state);
      return { ...reply, status: "recoveryClosed" };
    }
    if (recoverable && !clearedSave.has(state)) {
      pendingSave.add(state);
      return { ...reply, status: "uncertain", branchUse: "unknown" };
    }
    saved.add(state);
    return { ...reply, status: uncertain ? "uncertain" : "saved", branchUse: uncertain ? "unknown" : "free" };
  }
  if (options.get("raceFiles") === "text") {
    const preview = request.command.previewCommit;
    if ((inspect && (!base || moved)) || (preview && (!inspect || (saved.has(state) || pendingSave.has(state))))) throw new Error("unverified");
    return { ...target, ...(base && { againstRunBase: base, branchReview: {
      atBase: !moved, branchPaths: moved ? 1 : 0, overlappingWinnerPaths: moved ? 1 : 0,
    } }), status: preview ? "planned" : inspect ? "inspected" : "compared", generation: state.generation, runId,
      ...(preview && { candidate }),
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
