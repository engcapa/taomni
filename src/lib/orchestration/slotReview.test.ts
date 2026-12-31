import { describe, expect, it } from "vitest";
import { readSlotReview, sameSlotReview, slotReceipt, type SlotReview } from "./slotReview";

const prior: SlotReview = {
  generation: "gen", writer: "inst-" + "a".repeat(32), maxConcurrentSlots: 3,
  revision: "9007199254740992", vaultEpoch: "2",
};
const updated = { ...prior, maxConcurrentSlots: 5, revision: "9007199254740993" };
const valid = {
  ok: true, requestId: "edit", seq: "81", result: { slotReview: updated, maxConcurrentSlots: 5 },
};

describe("slot setting wire review", () => {
  it("binds exact writer, generation, Vault epoch and revision without rounding", () => {
    expect(readSlotReview(prior, "gen", 3)).toEqual(prior);
    expect(slotReceipt(valid, "edit", prior, 5)).toEqual(updated);
    expect(sameSlotReview(prior, { ...prior, revision: updated.revision })).toBe(false);
    expect(sameSlotReview(prior, { ...prior })).toBe(true);
    expect(sameSlotReview(null, null)).toBe(false);
    expect(slotReceipt(valid, "edit", { ...prior, revision: updated.revision }, 5)).toBeNull();
  });

  it.each([
    { generation: "another" }, { generation: "" }, { writer: "inst-x" }, { writer: "ro-" + "a".repeat(32) },
    { maxConcurrentSlots: 1.5 }, { maxConcurrentSlots: 0 }, { maxConcurrentSlots: 4 },
    { revision: "0001" }, { revision: "9223372036854775808" }, { vaultEpoch: "0" },
    { vaultEpoch: "18446744073709551616" }, { vaultEpoch: 1 }, { other: false },
  ])("rejects incomplete or implausible envelopes %j", (change) => {
    expect(readSlotReview({ ...prior, ...change }, "gen", 3)).toBeNull();
  });

  it.each([
    { ok: false }, { requestId: "foreign" }, { seq: undefined }, { seq: "0" }, { seq: "3.0" },
    { error: { code: "DENIED", retryable: false, messageKey: "example" } }, { result: undefined },
    { result: { maxConcurrentSlots: 5 } }, { result: { ...valid.result, maxConcurrentSlots: 6 } },
    { result: { ...valid.result, unknown: "x" } },
  ])("rejects mixed or mismatched replies %j", (change) => {
    expect(slotReceipt({ ...valid, ...change }, "edit", prior, 5)).toBeNull();
  });

  it("never treats a different writer or restored epoch as a save", () => {
    for (const change of [
      { generation: "other" }, { writer: "inst-" + "b".repeat(32) }, { vaultEpoch: "3" },
      { revision: "5" }, { maxConcurrentSlots: 4 },
    ]) {
      const result = { ...valid.result, slotReview: { ...updated, ...change } };
      expect(slotReceipt({ ...valid, result }, "edit", prior, 5)).toBeNull();
    }
  });
});
