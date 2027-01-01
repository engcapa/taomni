import { expect, it } from "vitest";
import type { OrchestrationTask } from "./ipc";
import { alternateOffer, coordinatorParameters, coordinatorReceipt, subCoordinatorOffer, validCoordinatorTitle } from "./subCoordinator";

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

it("rejects contradictory or recycled assignment receipts without claiming a refusal", () => {
  const taskId = "task-" + "0".repeat(32);
  const created = { requestId: "create", ok: true, seq: "25", next: "claim_or_observe", result: { taskId, state: "ready" } };
  const denied = { requestId: "create", ok: false, error: { code: "SCOPE_DENIED" } };
  for (const reply of [
    { ...created, error: false }, { ...created, draft: "omitted" },
    { ...denied, next: "claim_or_observe" }, { ...denied, result: false }, { ...denied, seq: 0 },
  ]) expect(coordinatorReceipt(reply, "create", "parent")).toBe("uncertain");
  expect(coordinatorReceipt(created, "create", "parent", undefined, new Set([taskId]))).toBe("uncertain");
});

const branchTitle = "Read the public introduction";
const prior = { taskId: "task-" + "c".repeat(32), state: "ready" as const, leaf: null };
const leaf = { taskId: "task-" + "b".repeat(32), state: "ready" as const };
const live = { taskId: "task-" + "a".repeat(32), state: "running" as const, leaf };
const additional = { ...view, turnNano: "100000000000000001", committedNano: "400000000000000004",
  limitNano: "700000000000000007", siblings: [live, prior] };
const next = { ...root, subCoordinator: undefined, additionalCoordinator: additional };
const extraCaps = [...caps, "delegate.additionalCoordinator"];
const mutate = (changes: Record<string, unknown>) => subCoordinatorOffer({
  ...next, additionalCoordinator: { ...additional, ...changes },
}, extraCaps, now);

it("separates the initial consent from a second appointment on the same root", () => {
  expect(mutate({})).toEqual(additional);
  expect(subCoordinatorOffer(next, extraCaps, now)).toBe(additional);
  expect(subCoordinatorOffer(root, extraCaps, now)).toBe(view);
  expect(subCoordinatorOffer({ ...root, additionalCoordinator: additional }, extraCaps, now)).toBeNull();
  expect(subCoordinatorOffer({ ...root, subCoordinator: additional }, extraCaps, now)).toBeNull();
  expect(subCoordinatorOffer({ ...next, additionalCoordinator: view }, extraCaps, now)).toBeNull();
  for (const cap of extraCaps) expect(subCoordinatorOffer(next, extraCaps.filter((c) => c !== cap), now)).toBeNull();
  expect(coordinatorParameters(additional, branchTitle).spec.delegateUnder).toEqual({
    review: additional, confirmed: true, oneReadOnlyChild: true, reviewedSiblings: true,
  });
});

it("counts all held turns once and includes room for earlier coordinators without a leaf", () => {
  for (const changes of [
    { limitNano: "700000000000000006" }, { committedNano: "400000000000000003" },
    { committedNano: "400000000000000005" }, { siblings: [live, { ...prior, state: "running", leaf: { ...leaf, taskId: live.taskId } }] },
  ]) expect(mutate(changes)).toBeNull();
  const seven = Array.from({ length: 7 }, (_, index) => ({ ...prior, taskId: "task-" + String(index).repeat(32) }));
  const funded = { siblings: seven, turnNano: "1", committedNano: "8", limitNano: "17" };
  expect(mutate(funded)).toMatchObject(funded);
  expect(mutate({ ...funded, limitNano: "16" })).toBeNull();
  expect(mutate({ ...funded, committedNano: "9", limitNano: "19", siblings: [...seven, prior] })).toBeNull();
});

it("rejects partial, reused, displaced or ambiguous prior task identities", () => {
  for (const siblings of [
    null, {}, [], [null], [live, live], [live, { ...prior, taskId: leaf.taskId }],
    [{ ...live, state: "ready" }, prior], [{ ...live, state: "other" }, prior],
    [{ ...live, leaf: undefined }, prior], [{ ...live, leaf: { ...leaf, private: true } }, prior],
    [{ ...live, leaf: { ...leaf, state: "failed" } }, prior], [{ ...live, leaf: live }, prior],
    [{ ...live, taskId: leaf.taskId }, prior], [live, { ...prior, taskId: "task-" + "0".repeat(31) }],
    [live, { ...prior, reason: "unexpected" }], [live, { ...prior, taskId: [prior.taskId] }],
  ]) expect(mutate({ siblings })).toBeNull();
  expect(mutate({ extra: true })).toBeNull();
  expect(subCoordinatorOffer({ ...next, id: live.taskId,
    additionalCoordinator: { ...additional, parentTaskId: live.taskId } }, extraCaps, now)).toBeNull();
});

it("never accepts a recycled coordinator or leaf as a new appointment", () => {
  const classify = (taskId: string) => coordinatorReceipt({
    requestId: "create", ok: true, seq: "4", result: { taskId, state: "ready" }, next: "claim_or_observe",
  }, "create", view.parentTaskId, additional.siblings);
  for (const row of [prior, live, leaf]) expect(classify(row.taskId)).toBe("uncertain");
  expect(classify("task-" + "d".repeat(32))).toBe("created");
});

const alternate = { review: "5".repeat(64), targetAgentId: "Codex" as const, signedLogin: true };
const otherCaps = [...caps, "delegate.alternateCoordinator"];

it("accepts only the one distinct, specifically reviewed local adapter", () => {
  const task = { ...root, alternateCoordinator: alternate };
  expect(alternateOffer(task, view, otherCaps)).toBe(alternate);
  expect(alternateOffer(task, view, caps)).toBeNull();
  expect(alternateOffer(task, { ...view }, otherCaps)).toBeNull();
  for (const change of [
    { review: view.review }, { review: "0" }, { review: "D".repeat(64) }, { review: 1 },
    { signedLogin: 0 }, { signedLogin: "true" }, { signedLogin: null }, { key: "invalid" },
    { targetAgentId: "Claude Code" }, { targetAgentId: "codex" }, { targetAgentId: "acp-v2" },
  ]) {
    const modified = { ...alternate, ...change } as typeof alternate;
    expect(alternateOffer({ ...task, alternateCoordinator: modified }, view, otherCaps)).toBeNull();
  }
  const peer = { ...view, agentId: "acp-v2" };
  expect(alternateOffer({ ...task, subCoordinator: peer, agentId: peer.agentId }, peer, otherCaps)).toBeNull();
});

it("keeps same-agent parameters intact and includes both decisions only for the alternate", () => {
  const same = coordinatorParameters(view, "Check labels");
  const other = coordinatorParameters(view, "Check labels", alternate);
  expect(other).toEqual({ ...same, agentId: "Codex", spec: {
    delegateUnder: { ...same.spec.delegateUnder, alternate, approvedAgent: true, approvedLogin: true },
  } });
  expect(same.spec.delegateUnder).not.toHaveProperty("alternate");
  expect(same.agentId).toBe("Claude Code");
});

it("requires a distinct supported adapter on each explicitly different roster entry", () => {
  const sibling = { taskId: "task-" + "f".repeat(32), state: "ready" as const, leaf: null, agentId: "Codex" as const };
  const group = { ...view, siblings: [sibling], committedNano: "20", turnNano: "10", limitNano: "50" };
  const task = { ...root, subCoordinator: undefined, additionalCoordinator: group };
  const permissions = [...otherCaps, "delegate.additionalCoordinator"];
  expect(subCoordinatorOffer(task, permissions, now)).toEqual(group);
  expect(subCoordinatorOffer(task, [...caps, "delegate.additionalCoordinator"], now)).toBeNull();
  for (const agentId of ["Claude Code", "acp-v2", "Codex ", null, undefined, 1]) {
    const entry = { ...sibling, agentId } as typeof sibling;
    expect(subCoordinatorOffer({ ...task, additionalCoordinator: { ...group, siblings: [entry] } }, permissions, now)).toBeNull();
  }
});

const completed = { ...leaf, state: "completed" as const, settledNano: "13" };
const finished = { ...additional, turnNano: "80", committedNano: "253", limitNano: "493",
  siblings: [{ ...live, leaf: completed }, prior] };
const finalCaps = [...extraCaps, "delegate.settledLeaf"];
function inspectCompleted(changes: Record<string, unknown>, permissions = finalCaps) {
  return subCoordinatorOffer({ ...next, additionalCoordinator: { ...finished, ...changes } }, permissions, now);
}

it("retains the exact debit, active holds and unassigned task room at the nanodollar boundary", () => {
  expect(inspectCompleted({})).toEqual(finished);
  expect(inspectCompleted({}, extraCaps)).toBeNull();
  expect(inspectCompleted({ committedNano: "252" })).toBeNull();
  expect(inspectCompleted({ limitNano: "492" })).toBeNull();
  expect(coordinatorParameters(finished, branchTitle).spec.delegateUnder).toEqual({
    review: finished, confirmed: true, oneReadOnlyChild: true, reviewedSiblings: true, reviewedSettlements: true,
  });
  expect(inspectCompleted({ committedNano: "240", siblings: [
    { ...live, leaf: { ...completed, settledNano: "0" } }, prior,
  ] })).toBeTruthy();
});

it("rejects unpriced, duplicated, stale and structurally ambiguous completions", () => {
  for (const settledNano of ["", null, undefined, 0, "1e1", "012", "-1", "1.0", "1".repeat(19)]) {
    expect(inspectCompleted({ siblings: [{ ...live, leaf: { ...completed, settledNano } }, prior] })).toBeNull();
  }
  for (const branch of [
    { ...live, state: "completed" }, { ...live, state: "ready" },
    { ...live, leaf: { ...completed, state: "ready" } },
    { ...live, leaf: { ...completed, taskId: prior.taskId } },
    { ...live, leaf: { ...completed, account: "private" } },
  ]) expect(inspectCompleted({ siblings: [branch, prior] })).toBeNull();
});

const closed = { ...live, state: "completed" as const, settledNano: "17", leaf: completed };
const debitPair = { ...finished, siblings: [closed, prior], committedNano: "190", limitNano: "430" };
const closedCaps = [...finalCaps, "delegate.closedBranch"];

it("includes both settled debits without freeing a previous delegation or double counting either hold", () => {
  expect(inspectCompleted(debitPair, closedCaps)).toEqual(debitPair);
  expect(inspectCompleted({ ...debitPair, committedNano: "189" }, closedCaps)).toBeNull();
  expect(inspectCompleted({ ...debitPair, limitNano: "429" }, closedCaps)).toBeNull();
  expect(inspectCompleted(debitPair)).toBeNull();
  expect(inspectCompleted(debitPair, [...extraCaps, "delegate.closedBranch"])).toBeNull();
  expect(coordinatorParameters(debitPair, branchTitle).spec.delegateUnder).toEqual({
    review: debitPair, confirmed: true, oneReadOnlyChild: true, reviewedSiblings: true,
    reviewedSettlements: true, reviewedClosedBranches: true,
  });
  expect(coordinatorReceipt({ ok: true, requestId: "same", seq: "33", next: "claim_or_observe",
    result: { taskId: closed.taskId, state: "ready" } }, "same", "root", debitPair.siblings)).toBe("uncertain");
});

it("requires a completed, independently priced child on each closed coordinator", () => {
  for (const branch of [
    { ...closed, leaf: null }, { ...closed, leaf }, { ...closed, leaf: { ...completed, taskId: closed.taskId } },
    { ...closed, state: "running" }, { ...closed, state: "failed" }, { ...closed, privateText: "omitted" },
    ...["", "00", "001", "0.1", undefined, null, 1, "-1", "1".repeat(19)].map((settledNano) => ({ ...closed, settledNano })),
  ]) expect(inspectCompleted({ ...debitPair, siblings: [branch, prior] }, closedCaps)).toBeNull();
  expect(inspectCompleted({ ...debitPair, committedNano: "173",
    siblings: [{ ...closed, settledNano: "0" }, prior] }, closedCaps)).toBeTruthy();
});

const unused = { ...closed, leaf: null, unusedAssignment: true as const };
const expiredSlot = { ...debitPair, siblings: [unused, prior], committedNano: "177", limitNano: "417" };
const receiptCaps = [...closedCaps, "delegate.unusedAssignment"];

it("charges only the retired coordinator while reserving space for every live unassigned child", () => {
  expect(inspectCompleted(expiredSlot, receiptCaps)).toEqual(expiredSlot);
  expect(inspectCompleted({ ...expiredSlot, committedNano: "176" }, receiptCaps)).toBeNull();
  expect(inspectCompleted({ ...expiredSlot, limitNano: "416" }, receiptCaps)).toBeNull();
  expect(inspectCompleted({ ...expiredSlot, committedNano: "160", limitNano: "400",
    siblings: [{ ...unused, settledNano: "0" }, prior] }, receiptCaps)).toBeTruthy();
  expect(coordinatorParameters(expiredSlot, branchTitle).spec.delegateUnder).toEqual({
    review: expiredSlot, confirmed: true, oneReadOnlyChild: true, reviewedSiblings: true,
    reviewedSettlements: true, reviewedUnusedAssignments: true,
  });
});

it("requires a distinct receipt and refuses a fabricated or contradictory unused assignment", () => {
  for (const permission of ["delegate.unusedAssignment", "delegate.closedBranch", "delegate.settledLeaf"]) {
    expect(inspectCompleted(expiredSlot, receiptCaps.filter((item) => item !== permission))).toBeNull();
  }
  for (const row of [
    { ...closed, leaf: null }, { ...closed, unusedAssignment: true }, { ...unused, state: "ready" },
    { ...unused, leaf: undefined }, { ...unused, dispatchId: "hidden" }, { ...unused, settledNano: "00" },
    ...[false, 1, "true", null, undefined].map((unusedAssignment) => ({ ...unused, unusedAssignment })),
  ]) expect(inspectCompleted({ ...expiredSlot, siblings: [row, prior] }, receiptCaps)).toBeNull();
});

it("never trades the review of an unused assignment for the review of a completed pair", () => {
  const both = { ...debitPair, siblings: [closed, { ...unused, taskId: prior.taskId }],
    committedNano: "127", limitNano: "287" };
  expect(inspectCompleted(both, receiptCaps)).toEqual(both);
  expect(coordinatorParameters(both, branchTitle).spec.delegateUnder).toMatchObject({
    reviewedClosedBranches: true, reviewedUnusedAssignments: true, reviewedSettlements: true,
  });
});
