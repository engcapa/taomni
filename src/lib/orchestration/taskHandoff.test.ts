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
  const read = () => readHandoffPreview(response, "request", selection, "Codex", Date.now());
  return { state, source, target, selection, response, preview, read };
}

describe("task handoff contract", () => {
  it("withholds the review and decision for an absent IPC envelope", () => {
    const { selection, preview } = setup();
    for (const broken of [null, undefined]) {
      expect(readHandoffPreview(broken as never, "req", selection, "Codex", Date.now())).toBeNull();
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
    const { response, selection, read, preview } = setup();
    expect(readHandoffPreview(response, "other", selection, "Codex", Date.now())).toBeNull();
    expect(readHandoffPreview(response, "request", selection, "Codex", preview.expiresAtMs)).toBeNull();
    for (const key of Object.keys(selection) as (keyof HandoffSelection)[]) {
      const changed = { ...selection, [key]: key === "fields" ? ["operation"] : "different" };
      expect(readHandoffPreview(response, "request", changed, "Codex", Date.now())).toBeNull();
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
