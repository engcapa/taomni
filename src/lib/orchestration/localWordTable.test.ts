import { beforeEach, expect, it, vi } from "vitest";
import {
  checkDocument, chooseDocument, clearDocument, readTable, reviewTable, wordArea,
  type DocumentTables, type TableReview,
} from "./localWordTable";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const owner = { context: crypto.randomUUID(), generation: "g", subscriptionId: "sub" };
const table = { index: 1, columns: 2, rows: 2 };
const hash = "35c10a4762e536a56fb0c6d031b28ab7a9698b24faaea65600bb83c0b622fef8";
const cells = ["A1", "B1", "A2", "B2"].map((address, index) => ({
  address, kind: "text", value: ["Task", "Status", "Pilot", "Ready"][index],
}));
const build = () => {
  const key = { context: owner.context, review: crypto.randomUUID(), kind: "wordTable", expiresAtMs: Date.now() + 90000 } as const;
  const file: DocumentTables = { ...key, name: "planning-notes.docx", bytes: 37997, digest: hash, tables: [table] };
  const decision = crypto.randomUUID();
  const result = { ...key, decision, table, range: "A1:B2", cells };
  const choice: TableReview = { ...key, decision, table, range: "A1:B2", width: 2, height: 2 };
  const ready = { ...key, decision, ready: true };
  const check = { ...key, decision, visible: true };
  return { file, choice, ready, result, check, signal: new AbortController().signal };
};
const commands = () => invoke.mock.calls.map(([, args]) => args.request.command.type);
beforeEach(() => { invoke.mockReset(); });

it("bounds all canonical addresses by the actual table and accepted rectangular range", () => {
  expect(wordArea("A1", table)?.addresses).toEqual(["A1"]);
  expect(wordArea("A1:B2", table)?.addresses).toEqual(["A1", "B1", "A2", "B2"]);
  const maximum = { index: 1, columns: 32, rows: 256 };
  expect(wordArea("Y237:AF256", maximum)?.addresses).toHaveLength(160);
  for (const value of ["A0", "a1", "A1:A1", "A1\n", "B2:A1", "$A$1", "B1:C1", "A1:A3", "A1:B3", "XFD1", "1", ""]) {
    expect(wordArea(value, table)).toBeUndefined();
  }
  for (const value of ["A1:I1", "A1:A21", "AG1", "A257", "A1:AF256"]) expect(wordArea(value, maximum)).toBeUndefined();
  expect(wordArea("A1", undefined)).toBeUndefined();
});

it("does not accept a workbook, unsafe filename, excess total cells, repeated index or extra chooser details", async () => {
  const { file } = build();
  for (const patch of [
    { path: "/private/file.docx" }, { digest: hash.toUpperCase() }, { context: crypto.randomUUID() },
    { review: owner.context }, { bytes: 4194305 }, { name: "~$temp.docx" }, { name: "evil.docm" },
    { name: "trap\u202edx.docx" }, { name: "a@b.docx" }, { name: "book.xlsx" }, { kind: "workbook" },
    { kind: null }, { expiresAtMs: Date.now() - 1 }, { expiresAtMs: Date.now() + 480000 },
    { tables: [] }, { tables: [{ ...table, rows: 0 }] }, { tables: [{ ...table, columns: 33 }] },
    { tables: [{ ...table, rows: 257 }] }, { tables: [table, table] }, { tables: [{ ...table, name: "leak" }] },
    { tables: [{ ...table, rows: 256, columns: 8 }, { ...table, index: 2 }] },
    { tables: Array.from({ length: 9 }, (_, i) => ({ ...table, index: i + 1 })) },
  ]) {
    invoke.mockResolvedValueOnce({ ...file, ...patch });
    await expect(chooseDocument(owner)).rejects.toThrow();
  }
});

it("accepts a cancellation only for the matching context and explicit DOCX format", async () => {
  const cancelled = { kind: "wordTable", context: owner.context, cancelled: true };
  invoke.mockResolvedValueOnce(cancelled);
  expect(await chooseDocument(owner)).toBeNull();
  for (const patch of [{ context: crypto.randomUUID() }, { kind: "workbook" }, { path: "source.docx" }]) {
    invoke.mockResolvedValueOnce({ ...cancelled, ...patch });
    await expect(chooseDocument(owner)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ context: owner.context, kind: "wordTable", cleared: true, review: "wrong" });
  await expect(clearDocument(owner)).rejects.toThrow();
  await expect(clearDocument(owner, "not-a-ticket")).rejects.toThrow();
});

it("keeps the approved table index, shape, digest scope and exact coordinates unchanged", async () => {
  const { file, choice } = build();
  for (const bad of [0, 1.5, 2]) await expect(reviewTable(owner, file, bad, "A1")).rejects.toThrow();
  await expect(reviewTable(owner, file, 1, "A2:C2")).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  for (const patch of [
    { decision: file.review }, { sheet: table }, { table: { ...table, rows: 3 } }, { table: { ...table, index: 2 } },
    { review: crypto.randomUUID() }, { width: 3 }, { height: 1 }, { range: "A2:B2" }, { kind: "workbook" },
    { expiresAtMs: choice.expiresAtMs - 1 }, { cells },
  ]) {
    invoke.mockResolvedValueOnce({ ...choice, ...patch });
    await expect(reviewTable(owner, file, 1, "A1:B2")).rejects.toThrow();
  }
});

it("rejects partial, mislabeled, formula, private, hidden or non-plain cells before any status publication", async () => {
  const { file, choice, ready, result, signal } = build();
  for (const patch of [
    { kind: "blank" }, { kind: "number", value: "4" }, { kind: "boolean", value: "true" },
    { value: "<script>" }, { value: "\u202e" }, { value: "A\x1b[0m" }, { value: "p ass w or d" },
    { value: "汉".repeat(86) }, { value: " =SUM(A1)" }, { value: "net/path" },
    { address: "B1" }, { formula: false }, { style: "hidden" },
  ]) {
    invoke.mockResolvedValueOnce(ready).mockResolvedValueOnce({ ...result, cells: [{ ...cells[0], ...patch }, ...cells.slice(1)] });
    await expect(readTable(owner, file, choice, signal)).rejects.toThrow();
  }
  for (const values of [cells.slice(1), [...cells, cells[0]], [...cells].reverse(),
    cells.map((cell, i) => ({ ...cell, value: ["se", "cret", "x", "ok"][i] }))]) {
    invoke.mockResolvedValueOnce(ready).mockResolvedValueOnce({ ...result, cells: values });
    await expect(readTable(owner, file, choice, signal)).rejects.toThrow();
  }
  expect(commands()).not.toContain("check");
});

it("requires one ready response, a matching reveal, and current visibility before returning values", async () => {
  const { file, choice, ready, result, check, signal } = build();
  for (const patch of [{ decision: crypto.randomUUID() }, { kind: "workbook" }, { ready: false }, { cells }]) {
    invoke.mockResolvedValueOnce({ ...ready, ...patch });
    await expect(readTable(owner, file, choice, signal)).rejects.toThrow();
  }
  expect(commands()).not.toContain("reveal");
  for (const patch of [{ table: { ...table, rows: 3 } }, { decision: crypto.randomUUID() }, { range: "A1" }, { review: crypto.randomUUID() }]) {
    invoke.mockResolvedValueOnce(ready).mockResolvedValueOnce({ ...result, ...patch });
    await expect(readTable(owner, file, choice, signal)).rejects.toThrow();
  }
  expect(commands()).not.toContain("check");
  for (const patch of [{ visible: false }, { decision: null }, { context: crypto.randomUUID() }, { expiresAtMs: file.expiresAtMs - 1 }]) {
    invoke.mockResolvedValueOnce(ready).mockResolvedValueOnce(result).mockResolvedValueOnce({ ...check, ...patch });
    await expect(readTable(owner, file, choice, signal)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(ready).mockResolvedValueOnce(result).mockResolvedValueOnce(check);
  expect(await readTable(owner, file, choice, signal)).toEqual(cells);
  invoke.mockResolvedValueOnce(check);
  await expect(checkDocument(owner, file)).rejects.toThrow();
});

it("never claims a cancelled result or retries a lost response", async () => {
  const { file, choice, ready, signal } = build();
  const abort = new AbortController();
  invoke.mockImplementationOnce(() => { abort.abort(); return Promise.resolve(ready); });
  await expect(readTable(owner, file, choice, abort.signal)).rejects.toThrow();
  expect(commands()).toEqual(["read"]);
  invoke.mockResolvedValueOnce(ready).mockRejectedValueOnce(new Error("lost"));
  await expect(readTable(owner, file, choice, signal)).rejects.toThrow();
  expect(commands()).toEqual(["read", "read", "reveal"]);
});
