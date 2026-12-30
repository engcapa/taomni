import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Cell } from "./localWorkbook";
import type { Audience } from "./publicWorkbook";
import {
  approveWord, checkWord, chooseWord, dismissWord, publicWordArea, reviewWord, revokeWord, wordDigest, wordHistory,
  type ChosenWord, type WordDisclosure,
} from "./publicWordTable";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const owner: Audience = {
  generation: "g", subscriptionId: "sub", runId: "run", taskId: "task", dispatchId: "dispatch", agentId: "Codex",
  context: "14435386-6a24-42f3-80f3-64fa9f95d442",
};
const base = { generation: owner.generation, subscriptionId: owner.subscriptionId, taskId: owner.taskId,
  dispatchId: owner.dispatchId, context: owner.context, purpose: "publicWordTable" };
const now = 1800000000000;
const review = "6a3dd3e5-beb8-4d96-bd4d-b228bc9ee452";
const proposal = "00d7efee-befa-4ec4-aa25-024a04f06a3e";
const operationId = "d3d96c60-bd0a-45dc-aa25-ceb94fabe4ab";
const consent = { content: true, recipient: true };
const proof = "1a9e257cf9a8516a0acea43fd2e5f395b389096c6632174fd53cc5ceb1ef7d62";
const table = { index: 2, rows: 2, columns: 2 };
const file = {
  name: "Public.docx", bytes: 37997, digest: "d".repeat(64), tables: [{ index: 1, rows: 3, columns: 2 }, table],
};
const selected: ChosenWord = { context: owner.context, file, review, expiresAtMs: now + 120000 };
const cells: Cell[] = [
  { address: "A1", kind: "text", value: "项目" }, { address: "B1", kind: "text", value: "Status" },
  { address: "A2", kind: "blank", value: "" }, { address: "B2", kind: "text", value: "Ready" },
];
const view: WordDisclosure = {
  ...selected, expiresAtMs: now + 60000, agentId: owner.agentId, runId: owner.runId, proposal, table, cells, range: "A1:B2",
};
const started = { ...base, status: "started", operationId, expiresAtMs: now + 59000, review, proposal };
const row = { operationId, dispatchId: "dispatch", startedAtMs: now, updatedAtMs: now + 1, expiresAtMs: now + 60000, state: "ready" };
const approve = () => approveWord(owner, selected, view, consent, () => true);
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

it("binds the UTF-8 display, ordered table manifest, identity and expiry to the native digest domain", async () => {
  expect(await wordDigest(owner, view)).toBe(proof);
  for (const change of [{ subscriptionId: "other" }, { generation: "old" }, { taskId: "other" }, { dispatchId: "other" }]) {
    expect(await wordDigest({ ...owner, ...change }, view)).not.toBe(proof);
  }
  for (const change of [
    { expiresAtMs: view.expiresAtMs - 1 }, { runId: "other" }, { agentId: "other" }, { context: operationId },
    { file: { ...file, tables: [...file.tables].reverse() } }, { file: { ...file, bytes: 99 } },
    { table: file.tables[0] }, { cells: [...cells].reverse() }, { range: "B2" },
  ]) expect(await wordDigest(owner, { ...view, ...change })).not.toBe(proof);
  invoke.mockResolvedValueOnce(started);
  expect(await approve()).toBe(operationId);
  expect(invoke).toHaveBeenCalledWith("orchestration_workbook_session", {
    request: { ...base, command: { type: "startPublicTable", proposal, review, projectionDigest: proof, confirmed: true,
      acknowledgePublicTable: true, acknowledgeRecipient: true } },
  });
});

it("only accepts native chooser receipts for this subscription with a complete bounded regular grid list", async () => {
  const good = { ...base, ...selected, status: "chosen" };
  invoke.mockResolvedValueOnce({ ...base, status: "cancelled" }).mockResolvedValueOnce(good);
  expect(await chooseWord(owner)).toBeNull();
  expect(await chooseWord(owner)).toEqual(selected);
  for (const change of [
    { purpose: "differences" }, { purpose: "wordTable" }, { subscriptionId: "other" }, { taskId: "other" },
    { dispatchId: "other" }, { context: review }, { generation: "old" }, { path: "file" },
    { expiresAtMs: now }, { expiresAtMs: now + 120001 }, { review: owner.context },
    ...[{ name: "a.xlsx" }, { name: "../private.docx" }, { name: "temporary@draft.docx" }, { bytes: 4194305 },
      { tables: [] }, { digest: "A".repeat(64) }, { sheets: [] }, { tables: [table] },
      { tables: [{ index: 1, rows: 257, columns: 1 }] }, { tables: [{ index: 1, rows: 3, columns: 33 }] },
      { tables: [{ index: 1, rows: 256, columns: 9 }] }].map((patch) => ({ file: { ...file, ...patch } })),
  ]) {
    invoke.mockResolvedValueOnce({ ...good, ...change });
    await expect(chooseWord(owner)).rejects.toThrow();
  }
});

it("accepts only a canonical public rectangle in the chosen table", async () => {
  const large = { index: 1, rows: 256, columns: 32 };
  expect(publicWordArea("Y249:AF256", large)?.addresses).toHaveLength(64);
  expect(publicWordArea("B2", table)?.addresses).toEqual(["B2"]);
  for (const range of ["A1:A9", "A1:I1", "B1:B1", "AF257", "B1:A1", "b2", "A01", "B1:C2,D1", "A1!A1"]) {
    expect(publicWordArea(range, large)).toBeUndefined();
  }
  for (const n of [0, 3, 1.5]) await expect(reviewWord(owner, selected, n, "A1")).rejects.toThrow();
  await expect(reviewWord(owner, selected, 2, "A1:B3")).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  invoke.mockResolvedValueOnce({ ...base, ...view, status: "tableReview" });
  expect((await reviewWord(owner, selected, 2, "A1:B2")).cells).toEqual(cells);
  expect(invoke.mock.calls[0][1].request.command).toEqual({ type: "reviewPublicTable", review, table: 2, range: "A1:B2" });
});

it("withholds reordered tables, incomplete disclosures, private fields and changed recipients", async () => {
  for (const change of [
    { review: proposal }, { proposal: review }, { proposal: owner.context }, { status: "review" },
    { expiresAtMs: now + 60001 }, { agentId: "other" }, { runId: "other" }, { sheet: {} },
    { file: { ...file, digest: "a".repeat(64) } }, { file: { ...file, tables: [{ ...file.tables[0], rows: 1 }, table] } },
    { table: file.tables[0] }, { table: { ...table, ordinal: 1 } }, { range: "B2" },
    { cells: cells.slice(1) }, { cells: [...cells].reverse() },
  ]) {
    invoke.mockResolvedValueOnce({ ...base, ...view, status: "tableReview", ...change });
    await expect(reviewWord(owner, selected, 2, view.range)).rejects.toThrow();
  }
});

it("blocks typed values, active content, invisible characters and labels fragmented across columns", async () => {
  for (const problem of [
    { kind: "number", value: "2" }, { kind: "boolean", value: "true" }, { kind: "formula" }, { extra: "other" },
    { value: "https://private.invalid" }, { value: "abc\u202e" }, { value: "=A1" }, { value: "測".repeat(86) },
    { value: "d".repeat(24) }, { value: "A P I Key" }, { value: "〈draft〉" },
  ]) {
    const bad = [{ ...cells[0], ...problem }, ...cells.slice(1)];
    invoke.mockResolvedValueOnce({ ...base, ...view, status: "tableReview", cells: bad });
    await expect(reviewWord(owner, selected, 2, view.range)).rejects.toThrow();
  }
  for (const [left, right] of [["pass", "word"], ["1234", "5678"], ["验", "证码"], ["pri vate", "key"]]) {
    const bad = cells.map((c, i) => i % 2 === 1 ? { ...c, value: i === 1 ? left : right } : c);
    invoke.mockResolvedValueOnce({ ...base, ...view, status: "tableReview", cells: bad });
    await expect(reviewWord(owner, selected, 2, view.range)).rejects.toThrow();
  }
});

it("checks every decision separately and refuses an expired or withdrawn digest computation", async () => {
  for (const choice of [{ content: false, recipient: true }, { content: true, recipient: false }]) {
    await expect(approveWord(owner, selected, view, choice, () => true)).rejects.toThrow();
  }
  let calls = 0;
  await expect(approveWord(owner, selected, view, consent, () => ++calls === 1)).rejects.toThrow();
  await expect(approveWord(owner, selected, { ...view, expiresAtMs: now }, consent, () => true)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
});

it("keeps check and discard bound to the original selection without granting a replacement", async () => {
  const reply = { ...base, status: "current", review, proposal, expiresAtMs: view.expiresAtMs };
  invoke.mockResolvedValueOnce(reply);
  await checkWord(owner, selected, view);
  for (const patch of [{ proposal: null }, { expiresAtMs: now + 1 }, { review: operationId }, { cells }]) {
    invoke.mockResolvedValueOnce({ ...reply, ...patch });
    await expect(checkWord(owner, selected, view)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...base, status: "dismissed", review: proposal });
  await expect(dismissWord(owner, review)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...base, status: "dismissed", review: null });
  await dismissWord(owner);
});

it("rejects borrowed, malformed and stale start acknowledgements with no retry", async () => {
  const changes = [{ operationId: review }, { operationId: proposal }, { operationId: owner.context }, { operationId: "bad" },
    { expiresAtMs: now + 60001 }, { review: operationId }, { dispatchId: "other" }, { cells }];
  for (const extra of changes) {
    invoke.mockResolvedValueOnce({ ...started, ...extra });
    await expect(approve()).rejects.toThrow();
  }
  expect(invoke).toHaveBeenCalledTimes(changes.length);
});

it("allows only opaque history and exact withdrawal acknowledgements", async () => {
  for (const bad of [[row, row], [{ ...row, file }], [{ ...row, state: "awaitingText" }],
    [{ ...row, updatedAtMs: now - 1 }], [{ ...row, expiresAtMs: now + 60001 }]]) {
    invoke.mockResolvedValueOnce({ ...base, status: "history", items: bad });
    await expect(wordHistory(owner)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...base, status: "history", items: [row] });
  expect(await wordHistory(owner)).toEqual([row]);
  for (const extra of [{ status: "consumed" }, { operationId: review }, { command: "cancel" }]) {
    invoke.mockResolvedValueOnce({ ...base, status: "revoked", operationId, ...extra });
    await expect(revokeWord(owner, operationId)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...base, status: "revoked", operationId });
  expect(await revokeWord(owner, operationId)).toBe("revoked");
});
