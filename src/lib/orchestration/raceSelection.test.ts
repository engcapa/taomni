import { expect, it } from "vitest";
import type { OrchestrationTask as Task } from "./ipc";
import { preservedCount, raceClosed, raceGroups } from "./raceSelection";

function contestant(id: string, options: Partial<Task> = {}): Task {
  return {
    id, runId: "r", agentId: "Codex", title: "[Race oak] private objective", branch: "private branch",
    state: "completed", openRaceId: "g", raceDispatchId: "d-" + id, planOnly: false, createdAtMs: 3, updatedAtMs: 7,
    requestedScope: ["worktree:read", "worktree:write"], attemptCount: 1, retryFailureStreak: 0, revision: "2",
    ...options,
  };
}
const a = contestant("a");
const b = contestant("b");
const c = contestant("c", { raceDispatchId: null, state: "failed" });
const choice = { raceId: "g", winnerTaskId: "a", expectedDispatchId: "d-a" };
const result = { raceId: "g", winnerTaskId: "a", winnerDispatchId: "d-a", preservedLosingWorktrees: ["x"] };
const reply = { ok: true, requestId: "req", seq: "2", result };

it("keeps separate 2- and 3-member contests and only the public model hint", () => {
  const extra = [contestant("q", { openRaceId: "h" }), contestant("y", { openRaceId: "h", title: "/other/private" })];
  const groups = raceGroups([a, b, c, ...extra], "r");
  expect(groups.map((g) => g.members.map((row) => row.dispatch))).toEqual([["d-a", "d-b", null], ["d-q", "d-y"]]);
  expect(groups[0].members[0].model).toBe("oak");
  expect(groups[1].members[1].model).toBe("");
  expect(JSON.stringify(groups)).not.toContain("private");
  expect(raceGroups([a, b], "other")).toEqual([]);
});

it.each<Partial<Task>>([
  { raceDispatchId: undefined }, { raceDispatchId: "d-b" }, { raceDispatchId: "/outside" },
  { state: "failed" }, { state: "running" }, { attemptCount: 0 }, { activeDispatchId: "replacement" },
  { dispatchState: "active" }, { slotHeld: true }, { operationId: "check" }, { failureReason: "EFFECT_UNKNOWN" },
])("refuses a stale, unknown or missing dispatch %o", (fields) => {
  const group = raceGroups([{ ...a, ...fields }, b], "r")[0];
  expect(group.members[0].dispatch).toBeNull();
});

it("hides malformed, duplicated or cross-run groups even if a task claims a successful dispatch", () => {
  for (const rows of [[a], [a, a], [a, b, c, contestant("d")], [a, { ...b, runId: "s" }],
    [a, { ...b, id: "/bad" }], [a, { ...b, requestedScope: [] }], [a, { ...b, planOnly: true }],
    [a, { ...b, parentTaskId: "parent" }], [a, b, { ...a, openRaceId: null }]]) {
    expect(raceGroups(rows, "r")).toEqual([]);
  }
});

it("accepts only existing unselected trees and no more than the remaining contestants", () => {
  for (const [count, size] of [[0, 2], [1, 2], [1, 3], [2, 3]]) {
    const preservedLosingWorktrees = ["x", "y"].slice(0, count);
    expect(preservedCount({ ...reply, result: { ...result, preservedLosingWorktrees } }, "req", choice, size)).toBe(count);
  }
  expect(preservedCount({ ...reply, result: { ...result, preservedLosingWorktrees: ["x", "y"] } }, "req", choice, 2)).toBeUndefined();
});

it("rejects contradictory envelopes and mismatched or private extra fields", () => {
  for (const bad of [{ ...reply, ok: false }, { ...reply, requestId: "old" }, { ...reply, seq: "-1" },
    { ...reply, error: { code: "IPC" } }, { ...reply, next: "more" }, { ...reply, result: null }]) {
    expect(preservedCount(bad as typeof reply, "req", choice, 3)).toBeUndefined();
  }
  for (const fields of [{ raceId: "h" }, { winnerTaskId: "b" }, { winnerDispatchId: "d-b" }, { path: "private" },
    ...[undefined, null, "x", ["x", "x"], ["x", " "], ["x", 1], ["x\0y"], ["x", "y", "z"]]
      .map((preservedLosingWorktrees) => ({ preservedLosingWorktrees }))]) {
    expect(preservedCount({ ...reply, result: { ...result, ...fields } }, "req", choice, 3)).toBeUndefined();
  }
});

it("requires explicit closure of every original contestant and the same completed attempt", () => {
  const group = raceGroups([a, b], "r")[0];
  const [x, y] = [a, b].map((task) => ({ ...task, openRaceId: null, raceDispatchId: undefined }));
  expect(raceClosed([x, y], "r", group, "a")).toBe(true);
  for (const rows of [[x], [x, y, y], [x, y, c], [x, b], [a, y],
    [x, { ...y, openRaceId: undefined }], [{ ...x, raceDispatchId: "d-a" }, y],
    [{ ...x, revision: "3" }, y], [{ ...x, attemptCount: 2 }, y], [x, { ...y, createdAtMs: 6 }]]) {
    expect(raceClosed(rows, "r", group, "a")).toBe(false);
  }
});
