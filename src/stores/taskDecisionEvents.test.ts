import { describe, expect, it, vi } from "vitest";
import { captureTaskDecision, expectTaskDecision, type DecisionEvent, type TaskDecision } from "./taskDecisionEvents";

const state = {
  connected: true, error: null, loading: false, generation: "generation", subscriptionId: "original",
  watermarkSeq: "9007199254740992", selectedTaskId: "current-task", windowLabel: "main",
};
const seq = "9007199254740993";
const taskId = state.selectedTaskId;
const runId = "run";
const choice = { raceId: "race-012345", winnerTaskId: "chosen", expectedDispatchId: "accepted" };
const race: TaskDecision = { kind: "race", taskId, runId, members: 2, choice };
const gateId = "gate-main-" + "a".repeat(32);
const gate: TaskDecision = { kind: "gate", taskId, runId, gateId };
const winner = {
  seq, generation: state.generation, runId, entityId: choice.raceId, createdAtMs: 123, revision: "2",
  eventType: "race.winner_selected", projection: {
    raceId: choice.raceId, winnerTaskId: choice.winnerTaskId, winnerDispatchId: choice.expectedDispatchId,
    preservedLosingWorktreeCount: 0,
  },
};
const release = {
  ...winner, entityId: gateId, eventType: "gate.resolved",
  projection: { gateId, targetId: taskId, state: "approved", decision: "allow" },
};
const batch = (...events: unknown[]) => ({ ok: true, requestId: "read", seq, result: { events } });
const setup = (target: TaskDecision = race) => {
  const read = vi.fn(async (_event: DecisionEvent) => {});
  const current = vi.fn(() => true);
  const stop = expectTaskDecision({ read, target, current });
  return { read, current, stop, accept: captureTaskDecision()! };
};

describe("early task decision events", () => {
  it("matches the original selection once, including zero existing checkouts and exact i64 sequences", async () => {
    const { accept, read } = setup();
    await accept(state, state, batch(winner), "read");
    expect(read).toHaveBeenCalledWith({ seq, evidence: 0 });
    expect(accept(state, state, batch(winner), "read")).toBeUndefined();
    expect(captureTaskDecision()).toBeUndefined();
    expect(read).toHaveBeenCalledTimes(1);
  });

  it("retains the original release and rejects ordinary gates, denials and another gate for the same task", async () => {
    const { accept, read } = setup(gate);
    const foreign = "gate-main-" + "b".repeat(32);
    for (const changed of [
      { eventType: "gate.opened" }, { revision: "1" }, { entityId: foreign },
      { entityId: foreign, projection: { ...release.projection, gateId: foreign } },
      { projection: { ...release.projection, decision: "deny" } },
      { projection: { ...release.projection, targetId: "neighbor" } },
      { projection: { ...release.projection, state: "denied" } },
    ]) expect(accept(state, state, batch({ ...release, ...changed }), "read")).toBeUndefined();
    expect(read).not.toHaveBeenCalled();
    await accept(state, state, batch(release), "read");
    expect(read).toHaveBeenCalledWith({ seq, evidence: gateId });

    const create = setup({ ...gate, gateId: null });
    const opened = { ...release, revision: "1", eventType: "gate.opened" };
    for (const id of ["gate-ordinary", "gate-main-invalid", gateId]) {
      await create.accept(state, state, batch({ ...opened, entityId: id,
        projection: { gateId: id, state: "open", targetId: taskId } }), "read");
    }
    expect(create.read).toHaveBeenCalledTimes(1);
    expect(create.read).toHaveBeenCalledWith({ seq, evidence: gateId });
  });

  it("falls back to normal synchronization on a gap, mixed batch, changed task, generation or private fields", () => {
    const { accept, stop, read } = setup();
    for (const reply of [
      batch(), batch(winner, winner), batch(null), { ...batch(winner), next: "idempotent_replay" },
      { ...batch(winner), ok: false }, { ...batch(winner), requestId: "other" },
      { ...batch(winner), seq: "9007199254740994" }, { ...batch(winner), seq: "0" + seq },
    ]) expect(accept(state, state, reply, "read")).toBeUndefined();
    for (const changed of [
      { seq: "0" }, { runId: "other" }, { entityId: "other" }, { createdAtMs: 0 },
      { generation: "prior" }, { eventType: "projection.invalidated" }, { revision: "1" },
    ]) expect(accept(state, state, batch({ ...winner, ...changed }), "read")).toBeUndefined();
    for (const delta of [
      { raceId: "other" }, { winnerTaskId: "other" }, { winnerDispatchId: "other" },
      { preservedLosingWorktreeCount: 2 }, { preservedLosingWorktreeCount: -1 },
      { preservedLosingWorktreeCount: "0" }, { preservedLosingWorktrees: ["private"] },
    ]) expect(accept(state, state, batch({ ...winner, projection: { ...winner.projection, ...delta } }), "read")).toBeUndefined();
    for (const changed of [
      { selectedTaskId: "neighbor" }, { loading: true }, { subscriptionId: null }, { error: "expired" },
      { windowLabel: "side" }, { connected: false }, { watermarkSeq: "9223372036854775807" },
    ]) {
      const source = { ...state, ...changed };
      expect(accept(source, source, batch(winner), "read")).toBeUndefined();
    }
    expect(accept(state, { ...state }, batch(winner), "read")).toBeUndefined();
    expect(read).not.toHaveBeenCalled();
    stop();
  });

  it("does not transfer an in-flight event to another operation or revive revoked authority", () => {
    const first = setup();
    const second = setup();
    expect(captureTaskDecision()).toBeUndefined();
    first.stop();
    expect(first.accept(state, state, batch(winner), "read")).toBeUndefined();
    second.current.mockReturnValue(false);
    expect(captureTaskDecision()?.(state, state, batch(winner), "read")).toBeUndefined();
    second.stop();
    expect(first.read).not.toHaveBeenCalled();
    expect(second.read).not.toHaveBeenCalled();
  });
});
