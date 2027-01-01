import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Audience, Chosen } from "./publicWorkbook";
import {
  approveComparison, checkComparison, chooseComparison, compareSheets, comparisonDigest, comparisonHistory,
  dismissComparison, revokeComparison, type Comparison,
} from "./workbookDifferences";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const owner: Audience = {
  generation: "g", subscriptionId: "sub", runId: "run", taskId: "task", dispatchId: "dispatch", agentId: "Codex",
  context: "14435386-6a24-42f3-80f3-64fa9f95d442",
};
const base = { generation: owner.generation, subscriptionId: owner.subscriptionId, taskId: owner.taskId,
  dispatchId: owner.dispatchId, context: owner.context, purpose: "differences" };
const now = 1800000000000;
const review = "6a3dd3e5-beb8-4d96-bd4d-b228bc9ee452";
const proposal = "00d7efee-befa-4ec4-aa25-024a04f06a3e";
const operationId = "d3d96c60-bd0a-45dc-aa25-ceb94fabe4ab";
const consent = { baseline: true, candidate: true, differences: true };

function fixture() {
  const baseline = { index: 1, name: "North" };
  const candidate = { index: 2, name: "South" };
  const choice: Chosen = {
    review, context: owner.context, expiresAtMs: now + 120000,
    file: { name: "sample.xlsx", digest: "e".repeat(64), bytes: 7115, sheets: [baseline, candidate] },
  };
  const offer: Comparison = {
    ...choice, proposal, expiresAtMs: now + 60000, agentId: owner.agentId, runId: owner.runId,
    baseline, candidate, range: "A1:B2",
    before: [
      { address: "A1", kind: "text", value: "福建" }, { address: "B1", kind: "number", value: "5.0" },
      { address: "A2", kind: "blank", value: "" }, { address: "B2", kind: "boolean", value: "true" },
    ],
    after: [
      { address: "A1", kind: "text", value: "福建" }, { address: "B1", kind: "number", value: "5" },
      { address: "A2", kind: "number", value: "3" }, { address: "B2", kind: "text", value: "true" },
    ],
    differences: [
      { address: "A1", change: "same" }, { address: "B1", change: "valueChanged" },
      { address: "A2", change: "added" }, { address: "B2", change: "typeChanged" },
    ],
  };
  return { choice, offer };
}

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  vi.spyOn(Date, "now").mockReturnValue(now);
  invoke.mockReset();
});
afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("binds the complete ordered UTF-8 proposal in the same field order as the desktop", async () => {
  const { offer, choice } = fixture();
  const expected = "1336b8ac7f82ff5a2defde688d41129daa38ea1142d9987f24c2f7d9bb368dfd";
  expect(await comparisonDigest(owner, offer)).toBe(expected);
  for (const other of [
    { ...owner, generation: "next" }, { ...owner, subscriptionId: "refresh" },
    { ...owner, taskId: "task-2" }, { ...owner, dispatchId: "other" },
  ]) expect(await comparisonDigest(other, offer)).not.toBe(expected);
  for (const patch of [
    { runId: "other" }, { agentId: "other" }, { context: "other" }, { review: "another" }, { proposal: "another" },
    { file: { ...offer.file, bytes: 7116 } }, { candidate: offer.baseline, baseline: offer.candidate },
    { range: "A1:A4" }, { before: offer.after }, { after: offer.before }, { expiresAtMs: offer.expiresAtMs - 1 },
    { differences: [...offer.differences].reverse() },
  ]) expect(await comparisonDigest(owner, { ...offer, ...patch })).not.toBe(expected);
  invoke.mockResolvedValueOnce({ ...base, status: "started", proposal, review, operationId, expiresAtMs: now + 50000 });
  await expect(approveComparison(owner, choice, offer, consent, () => true)).resolves.toBe(operationId);
  expect(invoke).toHaveBeenCalledWith("orchestration_workbook_session", { request: {
    ...base, command: { type: "startComparison", proposal, review, confirmed: true, projectionDigest: expected,
      acknowledgeBaseline: true, acknowledgeCandidate: true, acknowledgeDifferences: true },
  } });
});

it("does not alias a private, single-sheet, expired or different subscriber selection", async () => {
  const { choice } = fixture();
  for (const patch of [
    { purpose: "cells" }, { subscriptionId: "refresh" }, { dispatchId: "other" },
    { generation: "old" }, { context: crypto.randomUUID() }, { expiresAtMs: now }, { expiresAtMs: now + 120001 },
    { file: { ...choice.file, sheets: [choice.file.sheets[0]] } },
    { file: { ...choice.file, sheets: [choice.file.sheets[0], { index: 2, name: "NORTH" }] } },
    { file: { ...choice.file, path: "/tmp/private" } }, { action: "review" },
  ]) {
    invoke.mockResolvedValueOnce({ ...base, status: "chosen", ...choice, ...patch });
    await expect(chooseComparison(owner)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...base, status: "cancelled" });
  await expect(chooseComparison(owner)).resolves.toBeNull();
  invoke.mockResolvedValueOnce({ ...base, status: "chosen", ...choice });
  await expect(chooseComparison(owner)).resolves.toEqual(choice);
});

it("rejects malformed, out-of-bounds or equal sheet selections before IPC", async () => {
  const { choice } = fixture();
  for (const [left, right] of [[1, 1], [2, 2], [0, 1], [3, 1], [1, 1.5], [1, NaN]]) {
    await expect(compareSheets(owner, choice, left, right, "A1")).rejects.toThrow();
  }
  for (const invalid of ["", "A0", "a1", "A01", "A1\n", "A1:A1", "A1:A9", "A1:I1", "XFE1", "B2:A1", "A1,B2", "Sheet!A1"]) {
    await expect(compareSheets(owner, choice, 1, 2, invalid)).rejects.toThrow();
  }
  expect(invoke).not.toHaveBeenCalled();
});

it("independently recomputes every address, type, direction and change in the exact disclosed order", async () => {
  const { choice, offer } = fixture();
  const rows = offer.differences;
  for (const patch of [
    { context: proposal }, { agentId: "other" }, { runId: "stale" }, { purpose: "cells" },
    { taskId: "other" }, { dispatchId: "other" }, { subscriptionId: "another" }, { review: proposal },
    { proposal: review }, { range: "B2" }, { expiresAtMs: now + 60001 }, { raw: "hidden" },
    { file: { ...offer.file, digest: "f".repeat(64) } },
    { baseline: { index: 1, name: "new" } }, { candidate: { index: 2, name: "South", hidden: true } },
    { before: offer.after }, { after: [...offer.after].reverse() }, { before: [{ ...offer.before[0], address: "Z1" }, ...offer.before.slice(1)] },
    { differences: [...rows].reverse() }, { differences: rows.slice(0, 3) }, { differences: [...rows, rows[0]] },
    ...rows.flatMap((entry, index) => [
      { differences: rows.map((v, n) => n === index ? { ...entry, value: "secret" } : v) },
      { differences: rows.map((v, n) => n === index ? { ...entry, change: "removed" } : v) },
      { differences: rows.map((v, n) => n === index ? { ...entry, address: "A3" } : v) },
    ]),
  ]) {
    invoke.mockResolvedValueOnce({ ...base, status: "comparison", ...offer, ...patch });
    await expect(compareSheets(owner, choice, 1, 2, "A1:B2")).rejects.toThrow();
  }
  const reply = { ...base, status: "comparison", ...offer };
  invoke.mockResolvedValueOnce(reply);
  await expect(compareSheets(owner, choice, 1, 2, "A1:B2")).resolves.toEqual(reply);
});

it("blocks sensitive fragments across sides, unsupported cells and extra raw fields", async () => {
  const { offer, choice } = fixture();
  for (const pair of [
    ["api", "key"], ["key", "secret"], ["Bearer ", "credential"], ["A/B", "ok"], ["user@example.invalid", "ok"],
    ["=SUM(B3:B5)", "ok"], ["+1", "ok"], ["＝1", "ok"], ["ok", "12345678"], ["ok", "\u202eunsafe"],
  ]) {
    const before = [{ ...offer.before[0], value: pair[0] }, ...offer.before.slice(1)];
    const after = [{ ...offer.after[0], value: pair[1] }, ...offer.after.slice(1)];
    const differences = [{ address: "A1", change: "valueChanged" }, ...offer.differences.slice(1)];
    invoke.mockResolvedValueOnce({ ...base, status: "comparison", ...offer, before, after, differences });
    await expect(compareSheets(owner, choice, 1, 2, "A1:B2")).rejects.toThrow();
  }
  for (const patch of [{ formula: "A1" }, { kind: "link" }, { value: "x".repeat(257) }, { hidden: true }]) {
    const before = [{ ...offer.before[0], ...patch }, ...offer.before.slice(1)];
    invoke.mockResolvedValueOnce({ ...base, status: "comparison", ...offer, before });
    await expect(compareSheets(owner, choice, 1, 2, "A1:B2")).rejects.toThrow();
  }
});

it("requires all three acknowledgements and live authority before and after digest computation", async () => {
  const { choice, offer } = fixture();
  for (const key of ["baseline", "candidate", "differences"]) {
    await expect(approveComparison(owner, choice, offer, { ...consent, [key]: false }, () => true)).rejects.toThrow();
  }
  const current = vi.fn().mockReturnValueOnce(true).mockReturnValue(false);
  await expect(approveComparison(owner, choice, offer, consent, current)).rejects.toThrow();
  await expect(approveComparison(owner, choice, offer, consent, () => false)).rejects.toThrow();
  await expect(approveComparison(owner, choice, { ...offer, expiresAtMs: now }, consent, () => true)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  for (const patch of [
    { subscriptionId: "other" }, { proposal: crypto.randomUUID() }, { review: "other" },
    { expiresAtMs: offer.expiresAtMs + 1 }, { operationId: "opaque" }, { before: offer.before },
  ]) {
    invoke.mockResolvedValueOnce({ ...base, status: "started", review, proposal, expiresAtMs: now + 50000, operationId, ...patch });
    await expect(approveComparison(owner, choice, offer, consent, () => true)).rejects.toThrow();
  }
});

it("binds checks and cancellation to the exact current request and forbids extra reply fields", async () => {
  const { choice, offer } = fixture();
  const verified = { ...base, status: "current", review, proposal, expiresAtMs: offer.expiresAtMs };
  for (const patch of [{ proposal: null }, { expiresAtMs: choice.expiresAtMs }, { context: "another" }, { after: offer.after }]) {
    invoke.mockResolvedValueOnce({ ...verified, ...patch });
    await expect(checkComparison(owner, choice, offer)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(verified);
  await expect(checkComparison(owner, choice, offer)).resolves.toBeUndefined();
  invoke.mockResolvedValueOnce({ ...base, status: "dismissed", review: null });
  await expect(dismissComparison(owner, review)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...base, status: "revoked", operationId: proposal });
  await expect(revokeComparison(owner, operationId)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...base, status: "revoked", operationId });
  await expect(revokeComparison(owner, operationId)).resolves.toBe("revoked");
});

it("admits only bounded clean delivery metadata, never a second available decision for one dispatch", async () => {
  const row = { operationId, state: "ready", dispatchId: owner.dispatchId, startedAtMs: now, updatedAtMs: now, expiresAtMs: now + 60000 };
  for (const items of [
    [{ ...row, before: [] }], [{ ...row, state: "permissions" }], [{ ...row, state: "awaitingText" }],
    [{ ...row, updatedAtMs: now - 1 }], [{ ...row, expiresAtMs: now }], [row, row],
    [{ ...row, expiresAtMs: now + 60001 }], [{ ...row, updatedAtMs: now + 60000 }],
    [row, { ...row, operationId: proposal }], new Array(21).fill(row),
  ]) {
    invoke.mockResolvedValueOnce({ ...base, status: "history", items });
    await expect(comparisonHistory(owner)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...base, status: "history", items: [row] });
  await expect(comparisonHistory(owner)).resolves.toEqual([row]);
});

it("accepts 64 cells and 4096 UTF-8 bytes per sheet but rejects one extra byte on either side", async () => {
  const { offer, choice } = fixture();
  const range = "A1:H8";
  const addresses = Array.from({ length: 64 }, (_, i) => String.fromCharCode(65 + i % 8) + (1 + Math.floor(i / 8)));
  const before = addresses.map((address) => ({ address, kind: "text", value: "好".repeat(21) + "A" }));
  const after = addresses.map((address) => ({ address, kind: "text", value: "好".repeat(21) + "B" }));
  const differences = addresses.map((address) => ({ address, change: "valueChanged" }));
  const reply = { ...base, ...offer, status: "comparison", range, before, after, differences };
  invoke.mockResolvedValueOnce(reply);
  await expect(compareSheets(owner, choice, 1, 2, range)).resolves.toEqual(reply);
  for (const key of ["before", "after"] as const) {
    const bad = structuredClone(reply);
    bad[key][63].value += "!";
    invoke.mockResolvedValueOnce(bad);
    await expect(compareSheets(owner, choice, 1, 2, range)).rejects.toThrow();
  }
});

it.each([
  [["Pa", "ss", "word", "Stage"], ["North", "Zone", "New", "West"]],
  [["North", "Zone", "New", "West"], ["Pa", "ss", "word", "Stage"]],
  [["Ac", "s", "East", "Zone"], ["ces", "K e y", "West", "North"]],
  [["Pa", "East", "wo", "Zone"], ["ss", "West", "rd", "North"]],
  [["验", "East", "码", "Zone"], ["证", "West", "计划", "North"]],
])("withholds a split label on either sheet or in interleaved address order (%j and %j)", async (left, right) => {
  const { choice, offer } = fixture();
  offer.differences.forEach(({ address }, i) => {
    offer.before[i] = { address, kind: "text", value: left[i] };
    offer.after[i] = { address, kind: "text", value: right[i] };
    offer.differences[i].change = "valueChanged";
  });
  invoke.mockResolvedValueOnce({ ...base, ...offer, status: "comparison" });
  await expect(compareSheets(owner, choice, 1, 2, offer.range)).rejects.toThrow();
  await expect(checkComparison(owner, choice, offer)).rejects.toThrow();
  await expect(approveComparison(owner, choice, offer, consent, () => true)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(1);
});

it("keeps numeric grids distinct while preserving the existing adjacent pair restriction", async () => {
  const { choice, offer } = fixture();
  offer.differences.forEach(({ address }, i) => {
    offer.before[i] = { address, kind: "number", value: String(123 + i) };
    offer.after[i] = { address, kind: "number", value: String(456 + i) };
    offer.differences[i].change = "valueChanged";
  });
  invoke.mockResolvedValueOnce({ ...base, ...offer, status: "comparison" });
  await expect(compareSheets(owner, choice, 1, 2, offer.range)).resolves.toMatchObject(offer);
  offer.before[0].value = "1234";
  offer.after[0].value = "5678";
  invoke.mockResolvedValueOnce({ ...base, ...offer, status: "comparison" });
  await expect(compareSheets(owner, choice, 1, 2, offer.range)).rejects.toThrow();
});
