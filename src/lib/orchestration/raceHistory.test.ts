import { expect, it } from "vitest";
import type { OrchestrationTask as Task } from "./ipc";
import { agreesWithHistory, raceHistory } from "./raceHistory";

const seq = "9007199254740993";
const record = { raceId: "race-a", dispatchId: "d", eventSeq: seq, selectedAtMs: 24,
  contestantCount: 3, preservedLosingWorktreeCount: 2 };
const task: Task = {
  id: "a", runId: "r", agentId: "Codex", title: "private objective", branch: "private branch",
  state: "completed", openRaceId: null, planOnly: false, createdAtMs: 3, updatedAtMs: 7,
  requestedScope: ["worktree:read", "worktree:write"], attemptCount: 1, retryFailureStreak: 0, revision: "2",
  raceSelection: record,
};
const earlier = { ...record, raceId: "race-b", dispatchId: "e", eventSeq: "9007199254740992" };
const other = { ...task, id: "b", raceSelection: earlier };

it("uses the original count and orders by decimal event sequence without exposing the task body", () => {
  const history = raceHistory([other, task], "r", seq);
  expect(history).toEqual([{ ...record, winnerTaskId: "a" }, { ...earlier, winnerTaskId: "b" }]);
  expect(JSON.stringify(history)).not.toContain("private");
  expect(raceHistory([other, task], "r", earlier.eventSeq)).toEqual([history[1]]);
  expect(raceHistory([task], "s", seq)).toEqual([]);
  expect(raceHistory([task], "r", "not-a-cursor")).toEqual([]);
});

it("requires one matching task, closed contest, dispatch and event", () => {
  for (const conflict of [
    { ...other, id: task.id }, { ...other, openRaceId: record.raceId },
    { ...other, raceDispatchId: record.dispatchId },
    ...[{ raceId: record.raceId }, { dispatchId: record.dispatchId }, { eventSeq: seq }]
      .map((fields) => ({ ...other, raceSelection: { ...earlier, ...fields } })),
  ]) {
    expect(raceHistory([task, conflict], "r", seq)).toEqual([]);
  }
});

it.each<Partial<Task>>([
  { state: "failed" }, { openRaceId: "still-open" }, { openRaceId: undefined }, { raceDispatchId: "another" },
  { requestedScope: ["worktree:read"] }, { activeDispatchId: "new" }, { slotHeld: true },
  { operationId: "future" }, { parentTaskId: "other" }, { planOnly: true }, { raceSelection: undefined },
])("drops a changed or incomplete winner %o", (fields) => {
  expect(raceHistory([{ ...task, ...fields }], "r", seq)).toEqual([]);
});

it("rejects paths, extra fields, impossible counts and untrusted times", () => {
  for (const invalid of [{ eventSeq: "0" }, { eventSeq: "02" }, { eventSeq: "9223372036854775808" },
    { dispatchId: "/private" }, { raceId: "a b" }, { preservedLosingWorktrees: [] },
    { selectedAtMs: 2 }, { selectedAtMs: NaN }, { contestantCount: 4 }, { contestantCount: 2 },
    { preservedLosingWorktreeCount: -1 }, { preservedLosingWorktreeCount: 3 }, { preservedLosingWorktreeCount: 0.5 }]) {
    expect(raceHistory([{ ...task, raceSelection: { ...record, ...invalid } }], "r", seq)).toEqual([]);
  }
});

it("accepts an older core but requires matching evidence when a private record is supplied", () => {
  const choice = { raceId: record.raceId, winnerTaskId: task.id, expectedDispatchId: record.dispatchId };
  const agrees = (winner: Task, size = 3, at = seq, kept = 2) =>
    agreesWithHistory([winner], "r", seq, choice, size, at, kept);
  expect(agrees({ ...task, raceSelection: undefined })).toBe(true);
  expect(agrees(task)).toBe(true);
  expect(agrees(task, 2)).toBe(false);
  expect(agrees(task, 3, earlier.eventSeq)).toBe(false);
  expect(agrees(task, 3, seq, 0)).toBe(false);
  expect(agrees({ ...task, raceSelection: earlier })).toBe(false);
  expect(agrees({ ...task, raceSelection: { ...record, dispatchId: "foreign" } })).toBe(false);
});
