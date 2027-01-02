import { expect, it } from "vitest";
import type { OrchestrationResponse, OrchestrationTask } from "./ipc";
import { raceDraft, raceListed, raceModels, raceRefusal, raceRegistration, raceSource } from "./raceStart";
import { createSeedState } from "../../stubs/commands/orchestrationSeed";

const state = createSeedState();
const task = { ...state.tasks[0], planOnly: false };
const run = { ...state.runs[0], projectId: "/qa/projects/race-start" };
const draft = raceDraft("codex:模型-01\nclaude-code:team/standard-v2", "0.01")!;
const source = raceSource(run, task)!;
const target = { ...source, ...draft };
const raceId = "race-" + "c".repeat(32);
const contestants = draft.models.map((inputModel, i) => ({
  taskId: "task-" + String(i + 1).repeat(32), inputModel, budgetLimitNano: "10000000",
}));
const tasks = contestants.map(({ taskId }) => ({ ...task, id: taskId, openRaceId: raceId }));
const response = { ok: true, seq: "13", requestId: "request", result: {
  raceId, runId: run.id, sourceTaskId: task.id, sourceRevision: task.revision, contestants,
} };
const verify = (reply: unknown, before: OrchestrationTask[] = [task]) =>
  raceRegistration(reply as OrchestrationResponse, "request", target, before, "12");

it("binds the run objective, source revision and exact project, preferring a recorded base commit", () => {
  expect(source).toEqual({ runId: run.id, sourceTaskId: task.id, sourceRevision: task.revision,
    objective: run.objective, baseRef: run.baseRef, repoRoot: run.projectId });
  expect(raceSource(run, { ...task, baseCommit: "a".repeat(40) })?.baseRef).toBe("a".repeat(40));
  expect(raceSource(run, { ...task, requestedScope: ["worktree:write"] })).toEqual(source);
  for (const other of [{ ...run, state: "settled" as const }, { ...run, leadAgent: "Taomni Built-in" },
    { ...run, objective: "" }, { ...run, projectId: " " }, { ...run, id: "another" }]) {
    expect(raceSource(other, task)).toBeUndefined();
  }
  for (const other of [{ ...task, planOnly: true }, { ...task, planOnly: undefined }, { ...task, baseCommit: "" },
    { ...task, baseCommit: "-wrong" }, { ...task, baseCommit: "bad\nref" },
    { ...task, revision: "1.0" }, { ...task, requestedScope: ["worktree:read"] }]) {
    expect(raceSource(run, other)).toBeUndefined();
  }
});

it("preserves custom spellings, exact nano-USD and 200-byte boundaries after trimming", () => {
  const full = "codex:" + "模".repeat(64) + "ab";
  expect(raceDraft("  " + full + "  \n\n  cLaUde-Code:trial/v2 ", "999999999.999999999"))
    .toEqual({ models: [full, "cLaUde-Code:trial/v2"], perModelBudgetNano: "999999999999999999" });
  for (const id of [full + "c", "codex:hi\u0000there", "x\u202ey", "x\u2028y", "\ud800"]) {
    expect(raceModels(id + "\nClaude Code")).toBeUndefined();
  }
  expect(raceModels("Claude Code\nclaude code")).toBeUndefined();
  expect(raceDraft("Codex\nClaude Code", "0")).toBeUndefined();
});

it("requires the exact sequenced envelope and the original, ordered and newly registered contestants", () => {
  expect(verify(response)).toEqual({ raceId, taskIds: tasks.map((row) => row.id), seq: "13" });
  for (const patch of [{ ok: false }, { seq: "12" }, { seq: 13 }, { seq: undefined }, { seq: "013" },
    { seq: "9223372036854775808" }, { requestId: "other" }, { next: "unchecked" }, { result: null },
    { error: null }, { extra: "/private/checkout" }]) {
    expect(verify({ ...response, ...patch })).toBeUndefined();
  }
  const row = contestants[0];
  for (const patch of [{ runId: "different" }, { sourceTaskId: "T-142" }, { sourceRevision: "2" },
    { sourceRevision: 1 }, { checkout: "/private/path" }, { raceId: "raceX" }, { raceId: raceId.toUpperCase() },
    { contestants: null }, { contestants: [row] }, { contestants: contestants.slice().reverse() },
    { contestants: [row, ...contestants] }, { contestants: [row, ,] },
    ...[{ inputModel: "other" }, { budgetLimitNano: 10000000 }, { budgetLimitNano: "99999" },
      { taskId: contestants[1].taskId }, { taskId: "T-142" }, { worktreePath: "/private/root" }]
      .map((change) => ({ contestants: [{ ...row, ...change }, contestants[1]] }))]) {
    expect(verify({ ...response, result: { ...response.result, ...patch } })).toBeUndefined();
  }
  expect(verify(response, [{ ...tasks[0], openRaceId: null }])).toBeUndefined();
  expect(verify(response, [{ ...task, openRaceId: raceId }])).toBeUndefined();
});

it("requires each and only the acknowledged IDs once on a current subscription, independent of display order", () => {
  const registered = verify(response)!;
  expect(raceListed(registered, run.id, [task, ...tasks.slice().reverse()], "15")).toBe(true);
  expect(raceListed(registered, run.id, tasks, "12")).toBe(false);
  expect(raceListed(registered, run.id, tasks, "1e4")).toBe(false);
  for (const rows of [[tasks[0]], [tasks[0], tasks[0]], [...tasks, tasks[0]],
    [...tasks, { ...task, openRaceId: raceId }], [...tasks, { ...tasks[1], openRaceId: "other" }],
    ...[{ openRaceId: "other" }, { runId: "other" }, { id: "other" }, { planOnly: true },
      { requestedScope: ["worktree:read"] }, { parentTaskId: "other" }]
      .map((change) => [{ ...tasks[0], ...change }, tasks[1]])]) {
    expect(raceListed(registered, run.id, rows, "13")).toBe(false);
  }
});

it("does not substitute unknown, contradictory or internal error payloads for a definite rejection", () => {
  const receipt = { ok: false, requestId: "request", error: {
    code: "INVALID_INPUT", retryable: false, messageKey: "orch.error.invalidBudget",
  } };
  expect(raceRefusal(receipt, "request")).toBe("raceStartInvalidLimit");
  expect(raceRefusal(receipt, "other")).toBeUndefined();
  for (const patch of [{ ...receipt, next: "retry!" }, { ...receipt, result: response.result },
    { ...receipt, error: { ...receipt.error, code: "IPC" } },
    { ...receipt, error: { ...receipt.error, messageKey: "/private/credentials" } }]) {
    expect(raceRefusal(patch, "request")).toBeUndefined();
  }
});
