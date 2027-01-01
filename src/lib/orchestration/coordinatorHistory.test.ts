import { expect, it } from "vitest";
import type { OrchestrationTask } from "./ipc";
import { coordinatorHistory, coordinatorParameters, subCoordinatorOffer, type CoordinatorHistory } from "./subCoordinator";

const now = 1_800_000_000_000;
const caps = ["run.plan", "delegate.plan", "delegate.status", "delegate.subCoordinator",
  "delegate.additionalCoordinator", "delegate.closedBranch", "delegate.settledLeaf", "delegate.coordinatorHistory"];
const root: OrchestrationTask = {
  id: "task-1", agentId: "Codex", runId: "run-1", requestedScope: ["delegate.task", "worktree:read", "delegate.status"],
  state: "running", activeDispatchId: "dispatch-1", branch: "main", dispatchState: "active", planOnly: false,
  revision: "6", slotHeld: true, title: "Review", createdAtMs: now - 1000, updatedAtMs: now, attemptCount: 1,
  retryFailureStreak: 0,
};
const common = { parentTaskId: root.id, runId: root.runId, dispatchId: root.activeDispatchId!, revision: "6",
  agentId: "Codex", turnNano: "80", committedNano: "119", limitNano: "640", expiresAtMs: now + 60_000 };
const pair = {
  taskId: "task-" + "a".repeat(32), state: "completed" as const, settledNano: "14",
  leaf: { taskId: "task-" + "b".repeat(32), state: "completed" as const, settledNano: "25" },
};
const later = { ...pair, settlementOrder: "coordinatorFirst" as const };
const history: CoordinatorHistory = { ...common, reason: "coordinatorFirst", branchCount: 1, branches: [later] };
const approved = { ...common, siblings: [pair], review: "1".repeat(64) };

function read(changes: Record<string, unknown>, capabilities = caps) {
  return coordinatorHistory({ ...root, coordinatorHistory: { ...history, ...changes } }, capabilities, now);
}

it("preserves a legacy offer and rejects an old approval spliced into a read-only snapshot", () => {
  const old = { ...root, additionalCoordinator: approved };
  expect(subCoordinatorOffer(old, caps, now)).toEqual(approved);
  const mixed = { ...old, coordinatorHistory: history };
  expect(subCoordinatorOffer(mixed, caps, now)).toBeNull();
  expect(coordinatorHistory(mixed, caps, now)).toBeNull();
  expect(subCoordinatorOffer({ ...old, additionalCoordinator: { ...approved, siblings: [later] } }, caps, now)).toBeNull();
  expect(subCoordinatorOffer({ ...old, coordinatorHistory: undefined }, caps, now)).toBeNull();
  expect(coordinatorHistory({ ...root, coordinatorHistory: history, subCoordinator: undefined }, caps, now)).toBeNull();
  expect(() => coordinatorParameters({ ...history, review: approved.review }, "Review")).toThrow(TypeError);
  expect(() => coordinatorParameters({ ...approved, siblings: [later] }, "Review")).toThrow(TypeError);
  expect(read({ review: approved.review })).toBeNull();
  expect(read({ siblings: approved.siblings })).toBeNull();
  expect(coordinatorHistory({ ...root, coordinatorHistory: history, alternateCoordinator: {
    review: "2".repeat(64), targetAgentId: "Claude Code", signedLogin: true,
  } }, caps, now)).toBeNull();
});

it("requires both settled amounts, order of settlement and every original permission", () => {
  expect(read({})).toEqual(history);
  for (const cap of caps) expect(read({}, caps.filter((name) => name !== cap))).toBeNull();
  for (const patch of [
    { parentTaskId: "task-2" }, { runId: "run-2" }, { agentId: "Claude Code" }, { revision: "8" },
    { dispatchId: "dispatch-2" }, { expiresAtMs: now }, { expiresAtMs: now + 86_400_001 },
    { committedNano: "118" }, { committedNano: "120" }, { turnNano: "79" }, { branchCount: 2 },
    { branchCount: "1" }, { reason: "budget" }, { reason: "branchLimit" }, { reason: "unknown" },
    { branches: [] }, { branches: [null] }, { branches: [pair] }, { branches: [later, later], branchCount: 2 },
  ]) expect(read(patch)).toBeNull();
  for (const patch of [
    { state: "running" }, { leaf: null }, { leaf: { ...pair.leaf, taskId: pair.taskId } },
    { leaf: { taskId: pair.leaf.taskId, state: "ready" } }, { unusedAssignment: true },
    { settlementOrder: "childFirst" }, { settlementOrder: undefined }, { settlementOrder: "pending" },
    { settledNano: "014" }, { dispatchId: "private" }, { agentId: "Claude Code" },
  ]) expect(read({ branches: [{ ...later, ...patch }] })).toBeNull();
  for (const patch of [
    { parentTaskId: "other" }, { state: "failed" }, { slotHeld: false }, { attemptCount: 2 },
    { dispatchState: "fenced" }, { requestedScope: ["delegate.task", "worktree:read"] },
  ] as Partial<OrchestrationTask>[]) expect(coordinatorHistory({ ...root, ...patch, coordinatorHistory: history }, caps, now)).toBeNull();
});

it("recalculates exact remaining room, including reserved work and every unassigned child", () => {
  const debit = { reason: "budget", branches: [{ ...pair, settlementOrder: "childFirst" }] };
  expect(read({ ...debit, limitNano: "278" })).not.toBeNull();
  expect(read({ ...debit, limitNano: "279" })).toBeNull();
  const working = { taskId: pair.taskId, state: "running", leaf: { taskId: pair.leaf.taskId, state: "ready" } };
  const full = { reason: "budget", branches: [working], committedNano: "240", limitNano: "240" };
  expect(read(full)).not.toBeNull();
  expect(read({ ...full, branches: [{ ...working, settlementOrder: "childFirst" }] })).toBeNull();
  const queued = { reason: "budget", branches: [{ taskId: pair.taskId, state: "ready", leaf: null }],
    committedNano: "160", limitNano: "399" };
  expect(read(queued)).not.toBeNull();
  expect(read({ ...queued, limitNano: "400" })).toBeNull();
});

it("accepts up to eight verified assignments with separate alternate and unused receipts", () => {
  const branches = Array.from({ length: 8 }, (_, n) => ({ taskId: "task-" + String(n).repeat(32), state: "ready", leaf: null }));
  const full = { reason: "branchLimit", branches, branchCount: 8, committedNano: "720", limitNano: "2000" };
  expect(read(full)).not.toBeNull();
  expect(read({ ...full, branches: branches.slice(1) })).toBeNull();
  expect(read({ ...full, branches: [...branches, { ...branches[0], taskId: pair.taskId }], branchCount: 9 })).toBeNull();
  expect(read({ ...full, branches: [...branches.slice(1), branches[1]] })).toBeNull();
  const mixed = { branches: [later, { taskId: branches[0].taskId, state: "completed", leaf: null, settledNano: "0",
    agentId: "Claude Code", unusedAssignment: true }], branchCount: 2 };
  expect(read(mixed)).toBeNull();
  expect(read(mixed, [...caps, "delegate.alternateCoordinator", "delegate.unusedAssignment"])).not.toBeNull();
});
