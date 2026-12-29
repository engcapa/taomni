import { expect, it } from "vitest";
import type { OrchestrationTask } from "./ipc";
import { coordinatorParameters, coordinatorReceipt, subCoordinatorOffer, validCoordinatorTitle } from "./subCoordinator";

const now = 1_800_000_000_000;
const view = {
  review: "9".repeat(64), parentTaskId: "task-1", runId: "run-32", dispatchId: "dispatch-31", revision: "6",
  agentId: "Claude Code", turnNano: "250000000000000001", committedNano: "300000000000000001",
  limitNano: "800000000000000003", expiresAtMs: now + 60_000,
};
const caps = ["delegate.status", "delegate.plan", "delegate.subCoordinator", "run.plan"];
const root: OrchestrationTask = {
  subCoordinator: view, id: view.parentTaskId, agentId: view.agentId, runId: view.runId,
  requestedScope: ["delegate.task", "worktree:read", "delegate.status"], state: "running",
  activeDispatchId: view.dispatchId, branch: "main", dispatchState: "active", planOnly: false, revision: view.revision,
  slotHeld: true, title: "Review", createdAtMs: now - 1000, updatedAtMs: now, attemptCount: 1, retryFailureStreak: 0,
};
const check = (changes: Record<string, unknown>) => subCoordinatorOffer({ ...root, subCoordinator: { ...view, ...changes } }, caps, now);

it("compares the exact nanodollar boundary and binds all ten review fields to the parent", () => {
  expect(check({})).toEqual(view);
  for (const mutation of [
    { review: view.review + "0" }, { review: "G".repeat(64) }, { parentTaskId: "task-2" }, { agentId: "Codex" },
    { dispatchId: "dispatch-32" }, { revision: 6 }, { runId: "run-33" }, { extra: true }, { expiresAtMs: now },
    { expiresAtMs: now + 86_400_001 }, { expiresAtMs: now + 0.5 }, { turnNano: 1 }, { turnNano: "0001" },
    { turnNano: "250000000000000002" }, { limitNano: "800000000000000002" }, { limitNano: "10".repeat(10) },
    { committedNano: "250000000000000000" }, { committedNano: "300000000000000002" }, { committedNano: "+" },
  ]) expect(check(mutation)).toBeNull();
});

it("requires the active slot, first attempt, root status scope and all locally advertised capabilities", () => {
  for (const cap of caps) expect(subCoordinatorOffer(root, caps.filter((c) => c !== cap), now)).toBeNull();
  for (const changes of [
    { planOnly: undefined }, { planOnly: true }, { parentTaskId: "" }, { slotHeld: false }, { attemptCount: 2 },
    { dispatchState: "starting" }, { state: "waiting_input" }, { requestedScope: ["delegate.task", "worktree:read"] },
    { requestedScope: ["delegate.status", "delegate.task", "worktree:write"] },
    { activeDispatchId: null }, { revision: "7" }, { subCoordinator: undefined },
  ] as Partial<OrchestrationTask>[]) expect(subCoordinatorOffer({ ...root, ...changes }, caps, now)).toBeNull();
  expect(subCoordinatorOffer(undefined, caps, now)).toBeNull();
});

it("allows public objectives only and builds the exact personal task.create contract", () => {
  const publicText = "检查".repeat(85) + "OK";
  expect(validCoordinatorTitle(publicText)).toBe(true);
  for (const text of ["", " ", " trailing", "x ", publicText + "!", "\ud800", "a\u202Eb", "abc\u200B",
    "abc\u0000", "two\nlines", "tab\there", "AIza-private", "cookie=private", "vault:sample", "Bearer sensitive",
    "https://user:sensitive@sample.example", "token: sensitive"]) expect(validCoordinatorTitle(text)).toBe(false);
  expect(coordinatorParameters(view, publicText)).toEqual({
    runId: view.runId, parentTaskId: view.parentTaskId, agentId: view.agentId, title: publicText,
    requestedScope: ["worktree:read", "delegate.task"],
    spec: { delegateUnder: { review: view, confirmed: true, oneReadOnlyChild: true } },
  });
});

it("distinguishes a refusal from an ambiguous write and requires the original new task receipt", () => {
  const parent = "task-" + "d".repeat(32);
  const result = { taskId: "task-" + "a".repeat(32), state: "ready" };
  const response = { requestId: "create", ok: true, seq: "1", result, next: "claim_or_observe" };
  const classify = (raw: unknown) => coordinatorReceipt(raw, response.requestId, parent);
  expect(classify(response)).toBe("created");
  for (const code of ["SCOPE_DENIED", "PREVIEW_STALE"]) {
    expect(classify({ ok: false, requestId: response.requestId, error: { code } })).toBe("denied");
  }
  for (const partial of [
    { result: { ...result, taskId: parent } }, { seq: "0" }, { seq: "1.5" }, { result: { ...result, extra: 2 } },
    { requestId: "other" }, { error: {} }, { ok: false }, { next: "" }, { result: { ...result, state: "running" } },
    { result: undefined }, { result: { ...result, taskId: "other" } },
  ]) expect(classify({ ...response, ...partial })).toBe("uncertain");
  expect(classify(null)).toBe("uncertain");
  expect(classify({ ok: false, requestId: "create", error: { code: "IPC" } })).toBe("uncertain");
});
