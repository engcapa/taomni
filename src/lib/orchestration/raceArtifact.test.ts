import { expect, it } from "vitest";
import type { OrchestrationSubscriptionSnapshot as Snapshot, OrchestrationTask as Task } from "./ipc";
import { artifactStatus, raceArtifacts, withoutRaceArtifact, type RaceArtifactRecord } from "./raceArtifact";
import { raceHistory } from "./raceHistory";

const eventSeq = "9007199254740993";
const evidence: RaceArtifactRecord = {
  status: "complete", generation: "gen", runId: "r", taskId: "winner", raceId: "race-01", dispatchId: "d", eventSeq,
};
const task: Task = {
  id: "winner", runId: "r", agentId: "Codex", title: "private objective", branch: "private branch",
  state: "completed", openRaceId: null, planOnly: false, createdAtMs: 3, updatedAtMs: 7,
  requestedScope: ["worktree:read", "worktree:write"], attemptCount: 1, retryFailureStreak: 0, revision: "2",
  raceSelection: { eventSeq, raceId: "race-01", dispatchId: "d", selectedAtMs: 9, contestantCount: 2,
    preservedLosingWorktreeCount: 1 },
  raceArtifact: evidence,
};
const snap: Snapshot = {
  windowLabel: "main", subscriptionId: "sub-" + "a".repeat(32), capabilities: ["race.select", "run.tools"],
  generation: "gen", watermarkSeq: eventSeq, tasks: [task], approvals: [], questions: [],
  runs: [{ id: "r", projectId: "p", state: "settled", createdAtMs: 2, baseRef: "private",
    objective: "private", leadAgent: "Codex", policyVersion: "p" }],
  settings: { maxConcurrentSlots: 2, activeSlots: 0 },
};
const [winner] = raceHistory([task], "r", eventSeq);

it.each(["complete", "partial", "missing", "conflict"] as const)("shows only the exact registration status %s", (status) => {
  const index = raceArtifacts({ ...snap, tasks: [{ ...task, raceArtifact: { ...evidence, status } }] });
  expect(artifactStatus(index, winner, "r")).toBe(status);
  expect(artifactStatus(index, winner, "foreign")).toBeNull();
  expect(artifactStatus(index, { ...winner, eventSeq: "9007199254740992" }, "r")).toBeNull();
  expect(artifactStatus(index, { ...winner, dispatchId: "another" }, "r")).toBeNull();
  expect(JSON.stringify([...index!.winners])).not.toContain("private");
});

it("never treats omitted metadata or an invalid identity as absence of an artifact", () => {
  for (const invalid of [
    undefined, null, [], { ...evidence, localPath: "/private" }, { ...evidence, status: "verified" },
    ...Object.keys(evidence).map((key) => ({ ...evidence, [key]: "another" })),
  ]) {
    const tasks = [{ ...task, raceArtifact: invalid } as Task];
    expect(raceArtifacts({ ...snap, tasks })).toBeNull();
    expect(raceHistory(tasks, "r", eventSeq)).toEqual([winner]);
  }
  expect(withoutRaceArtifact(task)).not.toHaveProperty("raceArtifact");
  expect(withoutRaceArtifact(task).raceSelection).toEqual(task.raceSelection);
});

it("drops evidence on an open or duplicated race, replaced event, unknown Run or wrong subscription", () => {
  for (const fields of [
    { tasks: [task, { ...task, id: "other", runId: "other" }] },
    { tasks: [task, { ...task, id: "other", openRaceId: "race-01", raceSelection: undefined }] },
    { tasks: [{ ...task, raceSelection: undefined }] }, { tasks: [{ ...task, state: "failed" as const }] },
    { runs: [] }, { runs: [...snap.runs, ...snap.runs] }, { windowLabel: undefined }, { windowLabel: "other" },
    { generation: "stale" }, { watermarkSeq: "9007199254740992" }, { subscriptionId: "another" },
    { capabilities: undefined }, { capabilities: ["run.tools"] }, { capabilities: ["race.select"] },
  ]) expect(raceArtifacts({ ...snap, ...fields })).toBeNull();
});
