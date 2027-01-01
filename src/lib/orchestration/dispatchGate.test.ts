import { expect, it } from "vitest";
import { confirmedGate, dispatchOffer, gateApplied, type DispatchGate } from "./dispatchGate";
import type { OrchestrationTask as Task } from "./ipc";

const first: DispatchGate = {
  writer: "inst-" + "2".repeat(32), generation: "gen", vaultEpoch: "18446744073709551615",
  runId: "r", taskId: "t", taskRevision: "9007199254740992", gateId: null, revision: null,
};
const gateId = "gate-main-" + "a".repeat(32);
const held = { ...first, gateId, revision: "1", taskRevision: "9007199254740993" };
const released = { ...first, taskRevision: "9007199254740994" };
function snapshot(offer: DispatchGate, changes: Partial<Task> = {}): Task {
  return {
    id: "t", runId: "r", title: "Task", branch: "private", agentId: "worker", state: "ready",
    createdAtMs: 1, updatedAtMs: 9, planOnly: false, revision: offer.taskRevision, dispatchGate: offer,
    activeDispatchId: null, slotHeld: null, attemptCount: 0, retryFailureStreak: 0, ...changes,
  };
}

it("recognizes explicit new and existing holds without guessing from a public blocked label", () => {
  for (const state of ["ready", "pending"] as const) {
    expect(dispatchOffer(snapshot(first, { state }), "gen")).toEqual(first);
    expect(dispatchOffer(snapshot(held, { state }), "gen")).toEqual(held);
  }
  expect(dispatchOffer(snapshot(first, { state: "blocked_dependency" }), "gen")).toBeUndefined();
  expect(dispatchOffer(snapshot(held, { state: "blocked_dependency" }), "gen")).toEqual(held);
  expect(dispatchOffer(snapshot(held, { dispatchGate: undefined }), "gen")).toBeUndefined();
  expect(dispatchOffer(snapshot(held, { dispatchGate: null }), "gen")).toBeUndefined();
});

it.each<Partial<Task>>([
  { runId: "other" }, { id: "other" }, { revision: "9" }, { slotHeld: true }, { activeDispatchId: "d" },
  { dispatchState: "starting" }, { operationId: "check" }, { state: "running" }, { attemptCount: 1 },
  { planOnly: true }, { planOnly: undefined }, { state: "completed" }, { failureReason: "EFFECT_UNKNOWN" },
])("requires the exact unclaimed task for either action %o", (change) => {
  expect(dispatchOffer(snapshot(first, change), "gen")).toBeUndefined();
  expect(dispatchOffer(snapshot(held, change), "gen")).toBeUndefined();
});

it("rejects altered offers and unsafe IDs, including other kinds of gates and an injected expiration", () => {
  for (const changes of [
    { writer: "ro-" + "b".repeat(32) }, { writer: "inst-12" }, { writer: "" }, { generation: "old" },
    { vaultEpoch: "0" }, { vaultEpoch: "18446744073709551616" }, { vaultEpoch: "08" }, { vaultEpoch: 8 },
    { runId: "foreign" }, { taskId: "foreign" }, { gateId: undefined }, { gateId, revision: null },
    { gateId: null, revision: "1" }, { gateId, revision: "2" }, { gateId: "gate-" + "a".repeat(32), revision: "1" },
    { gateId: "gate-main-../bad", revision: "1" }, { expiresAtMs: 1 }, { token: "private" },
  ]) {
    const source = { ...first, ...changes } as DispatchGate;
    expect(dispatchOffer(snapshot(source), "gen")).toBeUndefined();
  }
  for (const id of ["", "/private", "r\nt"]) {
    expect(dispatchOffer(snapshot({ ...first, taskId: id }, { id }), "gen")).toBeUndefined();
  }
});

it("preserves exact task revisions and leaves room for release at the signed 64-bit boundary", () => {
  for (const taskRevision of ["0", "01", "-1", "9223372036854775807", "9223372036854775808"]) {
    expect(dispatchOffer(snapshot({ ...held, taskRevision }), "gen")).toBeUndefined();
  }
  const taskRevision = "9223372036854775806";
  expect(dispatchOffer(snapshot({ ...first, taskRevision }), "gen")).toBeUndefined();
  expect(dispatchOffer(snapshot({ ...held, taskRevision }), "gen")?.taskRevision).toBe(taskRevision);
  expect(dispatchOffer(snapshot({ ...first, taskRevision: "9223372036854775805" }), "gen")).toBeDefined();
});

it("checks command envelope, request, exact open or approved state and matching gate revision", () => {
  const result = { runId: "r", taskId: "t", gateId, state: "open", revision: "1" };
  const reply = { ok: true, requestId: "request", result, seq: "1" };
  const approved = { ...result, revision: "2", state: "approved" };
  expect(confirmedGate(reply, "request", first)).toBe(gateId);
  expect(confirmedGate({ ...reply, result: approved }, "request", held)).toBe(gateId);
  expect(confirmedGate({ ...reply, result: approved }, "request", first)).toBeUndefined();
  expect(confirmedGate(reply, "request", held)).toBeUndefined();
  for (const invalid of [{ ok: false }, { error: { code: "CONFLICT" } }, { requestId: "old" },
    { seq: undefined }, { seq: "0" }, { seq: "-1" }, { next: "later" }]) {
    expect(confirmedGate({ ...reply, ...invalid } as typeof reply, "request", first)).toBeUndefined();
  }
  for (const bad of [{ runId: "x" }, { taskId: "x" }, { gateId: "bad" }, { reason: "private" }, { revision: 1 }, { state: "active" }]) {
    expect(confirmedGate({ ...reply, result: { ...result, ...bad } }, "request", first)).toBeUndefined();
  }
  expect(confirmedGate({ ...reply, result: { ...approved, gateId: "gate-main-" + "b".repeat(32) } }, "request", held)).toBeUndefined();
});

it("binds the original holder on readback even through a pause and release cycle", () => {
  expect(gateApplied(snapshot(held), first, gateId)).toBe(true);
  expect(gateApplied(snapshot(released), held, gateId)).toBe(true);
  for (const offer of [first, held, { ...released, vaultEpoch: "1" }, { ...released, writer: "inst-" + "1".repeat(32) }]) {
    expect(gateApplied(snapshot(offer), held, gateId)).toBe(false);
  }
  expect(gateApplied(snapshot(held), first, "gate-main-" + "c".repeat(32))).toBe(false);
  expect(gateApplied(snapshot(released), held, "gate-main-" + "b".repeat(32))).toBe(false);
  expect(gateApplied(snapshot(released, { dispatchGate: undefined }), held, gateId)).toBe(false);
});

it("accepts only the exact dependency blocker or a coherent immediate first claim after release", () => {
  const waiting = snapshot(released, { dispatchGate: undefined, state: "blocked_dependency" });
  const active = snapshot(released, {
    dispatchGate: undefined, state: "running", revision: "9007199254740995", activeDispatchId: "d",
    attemptCount: 1, slotHeld: true, dispatchState: "starting",
  });
  expect(gateApplied(waiting, held, gateId)).toBe(true);
  expect(gateApplied({ ...waiting, attemptCount: 1 }, held, gateId)).toBe(false);
  expect(gateApplied(active, held, gateId)).toBe(true);
  expect(gateApplied({ ...active, dispatchState: "active" }, held, gateId)).toBe(true);
  expect(gateApplied(active, first, gateId)).toBe(false);
  for (const invalid of [{ activeDispatchId: null }, { attemptCount: 2 }, { revision: released.taskRevision },
    { slotHeld: false }, { runId: "r2" }, { dispatchState: "fenced" }, { operationId: "unknown" }]) {
    expect(gateApplied({ ...active, ...invalid }, held, gateId)).toBe(false);
  }
});
