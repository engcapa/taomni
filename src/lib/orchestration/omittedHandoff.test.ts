import { expect, it } from "vitest";
import { createSeedState } from "../../stubs/commands/orchestrationSeed";
import { portableExample, portableFixture } from "../../stubs/commands/orchestrationPortableHandoff";
import { portableSelection } from "./portableHandoff";
import { omittedBatches, omittedRequest, readOmittedCount } from "./omittedHandoff";

function sample() {
  const state = createSeedState();
  portableFixture(state);
  const source = state.tasks.find((task) => task.id === "T-145")!;
  const target = state.tasks.find((task) => task.id === "T-147")!;
  const portable = { budgetTokens: 1000, includeSummary: true, includeRecent: true };
  const selection = portableSelection(source, target, "review", [], portable)!;
  const preview = portableExample(selection, "b".repeat(32), true);
  const now = preview.expiresAtMs - 120000;
  const id = "recent5";
  const query = omittedRequest(preview, id, now)!;
  const result = { ...query, originalBytes: 13, reviewSent: 28, expiresAtMs: preview.expiresAtMs };
  const reply = { ok: true, requestId: "read", seq: "13", result };
  const read = (value: unknown, time = now) => readOmittedCount(value, "read", preview, id, time);
  return { preview, query, now, result, reply, read };
}

it("addresses only the budget tail of the original 32-batch window on an unexpired opt-in review", () => {
  const { preview, now, query } = sample();
  expect(query).toEqual({
    handoffId: "ho-" + "b".repeat(32), previewHash: "b".repeat(64), runId: "run-checkout-2",
    sourceTaskId: "T-145", sourceRevision: "1", targetThread: "T-147", itemId: "recent5",
  });
  expect(omittedBatches(preview).map((row) => row.itemId)).toEqual(
    Array.from({ length: 28 }, (_, i) => "recent" + (i + 5)));
  expect(omittedRequest(preview, "recent32", preview.expiresAtMs - 1)?.itemId).toBe("recent32");
  for (const key of ["", "task", "decision", "summary", "recent0", "recent4", "recent05", "recent33", "recent5 ", "earlier"]) {
    expect(omittedRequest(preview, key, now)).toBeNull();
  }
  expect(omittedRequest(preview, "recent5", now - 1)).toBeNull();
  expect(omittedRequest(preview, "recent5", preview.expiresAtMs)).toBeNull();
  preview.selection.portable.includeRecent = false;
  expect(omittedBatches(preview)).toEqual([]);
});

it("rejects ambiguous omissions, mixed fields and mismatched original source or target", () => {
  const { preview, now } = sample();
  const first = preview.omittedRanges[0];
  for (const change of [
    { sourceTaskId: "other" }, { targetThread: "other" }, { sourceRevision: 2 },
    { deliveryState: "pending" }, { handoffId: "another" }, { previewHash: "x".repeat(64) },
    { omittedRanges: [first, first] }, { omittedRanges: [{ ...first, itemId: "recent4" }] },
    { omittedRanges: [{ ...first, reason: "other" }] }, { omittedRanges: [{ ...first, content: "hidden" }] },
    { omittedRanges: [{ ...first, originalBytes: 15 }] }, { omittedRanges: [] },
    { selection: { ...preview.selection, fields: ["taskState"] } },
  ]) expect(omittedRequest(Object.assign({}, preview, change), "recent5", now)).toBeNull();
  expect(preview.omittedRanges).toHaveLength(28);
});

it("requires the exact operation envelope, all seven original values and the unchanged expiry", () => {
  const { preview, query, read, reply, result } = sample();
  expect(read(reply)).toBe(28);
  expect(read(reply, preview.expiresAtMs - 1)).toBe(28);
  expect(read(reply, preview.expiresAtMs)).toBeNull();
  for (const patch of [
    { ok: 1 }, { ok: false }, { requestId: "other" }, { result: null }, { next: "delivered" },
    { next: null }, { error: null }, { result: { ...result, expiresAtMs: result.expiresAtMs + 1 } },
    { result: { ...result, content: "review body" } }, { result: { ...result, originalBytes: "13" } },
  ]) expect(read({ ...reply, ...patch })).toBeNull();
  for (const name of Object.keys(query)) {
    expect(read({ ...reply, result: { ...result, [name]: "other" } })).toBeNull();
    expect(read({ ...reply, result: { ...result, [name]: undefined } })).toBeNull();
  }
  for (const seq of [undefined, 13, "-1", "1.2", "013", "18446744073709551616"]) {
    expect(read({ ...reply, seq })).toBeNull();
  }
  expect(read({ ...reply, seq: "18446744073709551615" })).toBe(28);
});

it("compares both UTF-8 lengths and admits only a single complete review count from 1 to 256", () => {
  const { preview, read, reply, result } = sample();
  for (const reviewSent of [1, 9, 10, 99, 100, 256]) {
    const originalBytes = new TextEncoder().encode("reviewSent:" + reviewSent).length;
    const receipt = { ...reply, result: { ...result, reviewSent, originalBytes } };
    preview.omittedRanges[0].originalBytes = originalBytes;
    expect(read(receipt)).toBe(reviewSent);
    preview.omittedRanges[0].originalBytes = originalBytes === 12 ? 13 : 12;
    expect(read(receipt)).toBeNull();
    expect(read({ ...reply, result: { ...receipt.result, originalBytes: preview.omittedRanges[0].originalBytes } })).toBeNull();
  }
  for (const reviewSent of [0, -1, 1.1, "10", 257, 999, null, NaN, Infinity]) {
    const originalBytes = new TextEncoder().encode("reviewSent:" + reviewSent).length;
    preview.omittedRanges[0].originalBytes = originalBytes;
    expect(read({ ...reply, result: { ...result, originalBytes, reviewSent } })).toBeNull();
  }
});
