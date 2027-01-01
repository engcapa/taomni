import { describe, expect, it } from "vitest";
import { createSeedState } from "../../stubs/commands/orchestrationSeed";
import { handoffFixture } from "../../stubs/commands/orchestrationHandoff";
import {
  handoffDecision, handoffFields, handoffSelection, handoffTarget, readHandoffPreview, readHandoffReceipt,
  type HandoffPreview, type HandoffSelection,
} from "./taskHandoff";

function setup() {
  const state = createSeedState();
  const source = state.tasks.find((t) => t.id === "T-145")!;
  const target = state.tasks.find((t) => t.id === "T-147")!;
  const selection = handoffSelection(source, target, "review", [...handoffFields])!;
  const response = handoffFixture(state, "handoff.prepare", selection, "request");
  const preview = response.result as HandoffPreview;
  const read = () => readHandoffPreview(response, "request", selection, "Codex", Date.now(), source);
  return { state, source, target, selection, response, preview, read };
}

describe("task handoff contract", () => {
  it("withholds the review and decision for an absent IPC envelope", () => {
    const { selection, preview, source } = setup();
    for (const broken of [null, undefined]) {
      expect(readHandoffPreview(broken as never, "req", selection, "Codex", Date.now(), source)).toBeNull();
      expect(readHandoffReceipt(broken as never, "req", preview.handoffId, "native")).toBeNull();
    }
  });

  it("requests only the exact task references and ordered field IDs", () => {
    const { source, target, selection, read, preview } = setup();
    expect(selection).toEqual({
      runId: "run-checkout-2", sourceTaskId: "T-145", sourceRevision: "1",
      targetThread: "T-147", targetRevision: "1", targetDispatch: "new",
      purpose: "review", fields: ["operation", "durationBucket", "errorCategory", "taskState"],
    });
    expect(handoffTarget({ ...source, handoffSource: false }, target)).toBe(false);
    for (const invalid of [
      { handoffTarget: false }, { runId: "other" }, { parentTaskId: "ancestor" }, { id: source.id },
      { agentId: "Taomni Built-in" }, { attemptCount: 1 }, { activeDispatchId: "active" },
      { operationId: "unknown" }, { planOnly: true }, { state: "running" as const },
    ]) expect(handoffTarget(source, { ...target, ...invalid })).toBe(false);
    const running = { ...target, state: "running" as const, activeDispatchId: "d1", dispatchState: "active", slotHeld: true };
    expect(handoffSelection(source, running, "diagnose", ["operation"])?.targetDispatch).toBe("d1");
    expect(handoffSelection(source, target, "diagnose", [])).toBeNull();
    expect(handoffSelection(source, target, "diagnose", ["taskState", "operation"])).toBeNull();
    expect(handoffSelection(source, target, "diagnose", ["operation", "operation"])).toBeNull();
    expect(handoffSelection({ ...source, revision: "0" }, target, "review", ["taskState"])).toBeNull();
    expect(read()).toEqual(preview);
  });

  it.each([
    { targetThread: "T-143" }, { targetAgent: "Claude Code" }, { sourceTaskId: "other" },
    { sourceRevision: 2 }, { handoffId: "ho-stub" }, { expiresAtMs: 1 }, { expiresAtMs: Number.MAX_SAFE_INTEGER },
    { previewHash: "a".repeat(63) }, { totalBytes: 1 }, { budgetBytes: 257 }, { deliveryState: "pending" },
    { omittedRanges: [{}] }, { body: "unknown property" }, { selectedItems: [] }, { selection: null },
  ])("rejects foreign or malformed preview metadata %o", (fields) => {
    const { read, preview } = setup();
    Object.assign(preview, fields);
    expect(read()).toBeNull();
  });

  it("correlates the original request and every exact descriptor", () => {
    const { response, selection, read, preview, source } = setup();
    expect(readHandoffPreview(response, "other", selection, "Codex", Date.now(), source)).toBeNull();
    expect(readHandoffPreview(response, "request", selection, "Codex", preview.expiresAtMs, source)).toBeNull();
    for (const key of Object.keys(selection) as (keyof HandoffSelection)[]) {
      const changed = { ...selection, [key]: key === "fields" ? ["operation"] : "different" };
      expect(readHandoffPreview(response, "request", changed, "Codex", Date.now(), source)).toBeNull();
    }
    preview.selectedItems.reverse();
    expect(read()).toBeNull();
  });

  it.each([{ label: "public" }, { kind: "summary" }, { priority: 0 }, { extra: true },
    { content: "private source" }, { content: "underMinute" }, { itemId: "taskState" }])(
    "rejects unreviewed values and cross-field substitutions %o", (change) => {
      const { preview, read } = setup();
      Object.assign(preview.selectedItems[0], change);
      preview.totalBytes = preview.selectedItems.reduce((n, item) => n + item.content.length, 0);
      expect(read()).toBeNull();
    });

  it("distinguishes a pending queue receipt from a withdrawal and never accepts a recipient acknowledgment", () => {
    const { preview, state } = setup();
    const decision = handoffDecision(preview, "native");
    const response = handoffFixture(state, "handoff.confirm", decision, "send");
    const read = () => readHandoffReceipt(response, "send", preview.handoffId, "native");
    expect(read()?.deliveryState).toBe("pending");
    expect(readHandoffReceipt(response, "other", preview.handoffId, "native")).toBeNull();
    expect(readHandoffReceipt(response, "send", preview.handoffId, "revoke")).toBeNull();
    expect(handoffFixture(state, "handoff.confirm", decision, "retry").ok).toBe(false);
    expect(handoffFixture(state, "handoff.ack", { ...decision, deliveryId: read()?.deliveryId }, "ack").ok).toBe(false);
    const original = read()!;
    for (const bad of [
      { handoffId: "other" }, { deliveryState: "injected" }, { deliveryId: "" }, { deliveryId: "del-no" },
      { body: "undisclosed" },
    ]) {
      response.result = { ...original, ...bad };
      expect(read()).toBeNull();
    }
    response.result = { ...original, deliveryState: "rejected", deliveryId: "" };
    expect(readHandoffReceipt(response, "send", preview.handoffId, "revoke")).toEqual(response.result);
  });
});

describe("original task evidence", () => {
  it.each([
    ["operation", "connection"], ["durationBucket", "underMinute"],
    ["taskState", "completed"], ["errorCategory", "limit"],
  ])("rejects a valid but unrelated %s even with an exact byte count", (key, value) => {
    const { preview, read } = setup();
    const item = preview.selectedItems.find((i) => i.itemId === key)!;
    Object.assign(item, { content: value });
    preview.totalBytes = preview.selectedItems.reduce((n, row) => n + row.content.length, 0);
    expect(read()).toBeNull();
  });

  it("withholds the offer when either scope disagrees with its discovery flag", () => {
    const { source, target } = setup();
    for (const requestedScope of [undefined, ["vault.read"], ["mail.list"], ["worktree:read", "model.secret"]]) {
      expect(handoffTarget({ ...source, requestedScope }, target)).toBe(false);
      expect(handoffTarget(source, { ...target, requestedScope })).toBe(false);
    }
    expect(handoffTarget(source, { ...target, requestedScope: ["db.mysql.describe"] })).toBe(false);
  });
});

describe("source fact classifications", () => {
  function verify(changes: Partial<ReturnType<typeof setup>["source"]>, key: string, value: string) {
    const { source, read, preview } = setup();
    Object.assign(source, changes);
    const selected = preview.selectedItems.find((item) => item.itemId === key)!;
    Object.assign(selected, { content: value });
    preview.totalBytes = preview.selectedItems.reduce((n, item) => n + item.content.length, 0);
    expect(read()).toEqual(preview);
  }

  it.each([
    [[], "other"], [["worktree:read"], "workspaceRead"], [["worktree:write"], "workspaceChange"],
    [["worktree:read", "model.request"], "modelRequest"], [["worktree:exec"], "other"],
    [["db.postgres.describe", "redis.get", "hbase.get"], "database"], [["git.log"], "revisionControl"],
    [["ssh.verify_tree", "terminal.run", "tunnel.read_health"], "connection"],
    [["storage.object_size", "sftp.verify_file", "fs.list_selected"], "files"],
    [["model.request", "worktree:write"], "other"], [["worktree:read", "workspace.build"], "other"],
  ] as [string[], string][])("compares the operation derived from %j", (requestedScope, value) => {
    verify({ requestedScope }, "operation", value);
  });

  it.each([
    [null, "noneRecorded"], ["", "unclassified"], ["unknown internal detail", "unclassified"],
    ["EFFECT_UNKNOWN", "uncertain"], ["EXIT_UNVERIFIED", "uncertain"], ["WORKER_LOST", "uncertain"],
    ["TIMEOUT", "timeout"], ["WORKER_TIMEOUT", "timeout"], ["DEADLINE_EXCEEDED", "timeout"],
    ["POLICY_DENIED", "denied"], ["PERMISSION_DENIED", "denied"], ["CAPABILITY_DENIED", "denied"],
    ["BUDGET_EXCEEDED", "limit"], ["RATE_LIMITED", "limit"],
  ] as [string | null, string][])("matches only the finite class of %s", (failureReason, value) => {
    verify({ failureReason }, "errorCategory", value);
  });

  it.each([
    [0, "underMinute"], [59999, "underMinute"], [60000, "oneToTenMinutes"],
    [599999, "oneToTenMinutes"], [600000, "tenToSixtyMinutes"], [3599999, "tenToSixtyMinutes"],
    [3600000, "hourOrLonger"],
  ] as [number, string][])("uses the two snapshot timestamps for %i ms", (elapsed, value) => {
    verify({ createdAtMs: 1, updatedAtMs: 1 + elapsed }, "durationBucket", value);
  });

  it.each([
    { createdAtMs: -1 }, { updatedAtMs: 1 }, { updatedAtMs: Number.MAX_SAFE_INTEGER },
    { createdAtMs: 1.5 }, { id: "another" }, { runId: "another" }, { revision: "3" }, { handoffSource: false },
  ])("rejects missing or changed evidence %j", (change) => {
    const { source, read } = setup();
    Object.assign(source, change);
    expect(read()).toBeNull();
  });
});
