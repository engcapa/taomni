import { expect, it } from "vitest";
import { createSeedState } from "../../stubs/commands/orchestrationSeed";
import { handoffSettlements } from "./handoffSettlement";
import type { OrchestrationSubscriptionSnapshot } from "./ipc";

function setup(field = "readIssue", engine = "postgres") {
  const snapshot: OrchestrationSubscriptionSnapshot = {
    ...createSeedState(), subscriptionId: "sub-" + "b".repeat(32), windowLabel: "main",
    watermarkSeq: "9007199254740993", settings: { maxConcurrentSlots: 3, activeSlots: 2 },
  };
  const source = snapshot.tasks.find((t) => t.id === "T-145")!;
  const recipient = snapshot.tasks.find((t) => t.id === "T-147")!;
  const handoffId = "ho-" + "a".repeat(32);
  const deliveryId = "del-" + "c".repeat(32);
  const at = source.createdAtMs + 120000;
  source.requestedScope = ["worktree:read", "db." + engine + ".describe"];
  source.handoff = { handoffId, deliveryId, deliveryState: "injected", recipient: recipient.id,
    sourceTaskId: source.id, fields: ["taskState", field], omittedCount: 0 };
  recipient.state = "completed";
  recipient.attemptCount = 1;
  recipient.updatedAtMs = at;
  const row = { generation: snapshot.generation, runId: source.runId, sourceTaskId: source.id, handoffId, deliveryId,
    recipient: recipient.id, field, outcome: "succeeded", attempt: 1, receivedAtMs: at, settledAtMs: at,
    receivedSeq: "9007199254740992", settledSeq: "9007199254740993" };
  Object.assign(source, { handoffSettlement: row });
  const read = (now = at) => handoffSettlements(snapshot, now).get(source.id);
  return { at, snapshot, source, recipient, row, read };
}

it.each([["readIssue", "postgres"], ["mysqlReadIssue", "mysql"], ["mariadbReadIssue", "mariadb"]])(
  "R2828 permits same-millisecond receipt and settlement with ordered i64 sequences for %s", (field, engine) => {
    const { at, row, read } = setup(field, engine);
    const value = read();
    expect(value).toEqual({ attempt: 1, outcome: "succeeded", receivedAtMs: at, settledAtMs: at });
    row.outcome = "cancelled";
    expect(value?.outcome).toBe("succeeded");
    expect(read()).toBeUndefined();
  });

it("R2828 rejects incomplete, contradictory or foreign dispatch evidence", () => {
  // Derive all one-millisecond conflicts from this exact receipt.
  const { at, source, row, read } = setup();
  expect(read()).toBeDefined();
  for (const changes of [
    { receivedSeq: "0" }, { receivedSeq: 1 }, { settledSeq: "01" }, { receivedSeq: "9007199254740993" },
    { settledSeq: "9007199254740994" }, { receivedSeq: "9223372036854775808" }, { settledSeq: "2" },
    { outcome: "completed" }, { attempt: 0 }, { attempt: 1.5 }, { attempt: 2 }, { attempt: "1" },
    { generation: "other" }, { runId: "different" }, { sourceTaskId: "T-144" }, { recipient: "T-146" },
    { field: "taskState" }, { handoffId: "ho-" + "d".repeat(32) }, { deliveryId: "del-" + "b".repeat(32) },
    { extra: "private" }, { receivedAtMs: NaN }, { receivedAtMs: at + 1 }, { receivedAtMs: 1 },
    { settledAtMs: "1" }, { settledAtMs: at - 1 }, { settledAtMs: at + 1 }, { settledAtMs: Infinity },
  ]) {
    Object.assign(source, { handoffSettlement: { ...row, ...changes } });
    expect(read(), JSON.stringify(changes)).toBeUndefined();
  }
  for (const field of Object.keys(row)) {
    const partial = { ...row };
    Reflect.deleteProperty(partial, field);
    Object.assign(source, { handoffSettlement: partial });
    expect(read(), field).toBeUndefined();
  }
});

it("R2828 requires a unique current pair, ordered diagnosis and matching injected delivery", () => {
  for (const mode of ["source", "recipient", "run", "plan", "kind", "scope", "fields", "pending", "attempt",
    "omission", "mismatch", "clock", "watermark"]) {
    const { at, snapshot, source, recipient, read } = setup();
    if (mode === "source") snapshot.tasks.push(source);
    if (mode === "recipient") snapshot.tasks.push(recipient);
    if (mode === "run") snapshot.runs.push(snapshot.runs.find((run) => run.id === source.runId)!);
    if (mode === "plan") recipient.planOnly = true;
    if (mode === "kind") recipient.agentId = "other";
    if (mode === "scope") source.requestedScope = ["worktree:read", "db.mysql.describe"];
    if (mode === "fields") source.handoff!.fields.reverse();
    if (mode === "pending") source.handoff!.deliveryState = "pending";
    if (mode === "attempt") recipient.activeDispatchId = "running";
    if (mode === "omission") source.handoff!.omittedCount = 1;
    if (mode === "mismatch") source.handoff!.sourceTaskId = recipient.id;
    if (mode === "watermark") snapshot.watermarkSeq = "9223372036854775808";
    expect(read(mode === "clock" ? at - 1 : at), mode).toBeUndefined();
  }
});
