import { beforeEach, expect, it, vi } from "vitest";
import {
  checkCsv, chooseCsv, clearCsv, csvArea, csvLiterals, readCsv, reviewCsv,
  type CsvFile, type CsvLayout, type CsvReview,
} from "./localCsvRange";
import type { Cell } from "./localWorkbook";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const owner = { context: crypto.randomUUID(), generation: "g", subscriptionId: "sub" };
const layout: CsvLayout = { rows: 4, columns: 4, bom: true, endings: "crlf" };
const hash = "5cc5014dae3105ab73a9a35499c0317762fa5f0705f73130b06d6e27c220c297";
const sample = () => {
  const key = { context: owner.context, review: crypto.randomUUID(), kind: "csv", expiresAtMs: Date.now() + 90000 } as const;
  const file: CsvFile = { ...key, name: "orchard.csv", bytes: 102, digest: hash, layout };
  const decision = crypto.randomUUID();
  const choice: CsvReview = { ...key, decision, layout, range: "B2:D2", width: 3, height: 1 };
  const cells: Cell[] = [
    { address: "B2", kind: "text", value: "Red, blue" },
    { address: "C2", kind: "text", value: "07" },
    { address: "D2", kind: "blank", value: "" },
  ];
  return {
    file, choice, cells, ready: { ...key, decision, ready: true },
    result: { ...key, decision, layout, range: choice.range, cells },
    status: { ...key, decision, visible: true }, signal: new AbortController().signal,
  };
};
const requests = () => invoke.mock.calls.map(([, args]) => args.request);
const calls = () => requests().map((v) => v.command.type);
beforeEach(() => { invoke.mockReset(); });

it("uses a dedicated owner command with no path or table and checks the original ticket after reveal", async () => {
  const { file, choice, ready, result, cells, status, signal } = sample();
  invoke.mockResolvedValueOnce(file).mockResolvedValueOnce(choice).mockResolvedValueOnce(ready)
    .mockResolvedValueOnce(result).mockResolvedValueOnce(status);
  expect(await chooseCsv(owner)).toEqual(file);
  expect(await reviewCsv(owner, file, 1, choice.range)).toEqual(choice);
  expect(await readCsv(owner, file, choice, signal)).toEqual(cells);
  const { review, decision, range } = choice;
  expect(requests()).toEqual([
    { type: "choose" }, { type: "reviewCsv", review, range },
    { type: "read", review, decision, privateOnly: true, confirmed: true },
    { type: "reveal", review, decision }, { type: "check", review },
  ].map((command) => ({ ...owner, kind: "csv", command })));
  expect(invoke.mock.calls.every(([cmd]) => cmd === "orchestration_local_workbook")).toBe(true);
});

it("validates the metadata before showing a file name or enabling review", async () => {
  const { file } = sample();
  for (const patch of [
    { kind: "wordTable" }, { context: crypto.randomUUID() }, { review: owner.context },
    { bytes: 524289 }, { bytes: 2 }, { bytes: 100.5 }, { digest: "A".repeat(64) },
    { name: "dir/orchard.csv" }, { name: "test.csv.exe" }, { name: "user@local.csv" },
    { expiresAtMs: Date.now() }, { expiresAtMs: Date.now() + 150000 },
    { title: "Region" }, { cells: [] }, { entries: [] }, { path: "private" },
  ]) {
    invoke.mockResolvedValueOnce({ ...file, ...patch });
    await expect(chooseCsv(owner)).rejects.toThrow();
  }
});

it("rejects oversized inconsistent or ambiguous layouts and accepts a lone record without a line ending", async () => {
  const { file } = sample();
  for (const patch of [
    { rows: 0 }, { rows: 4097 }, { rows: 1.5 }, { columns: 1 }, { columns: 65 },
    { columns: 64, rows: 2049 }, { bom: 1 }, { endings: "none" }, { endings: "cr" }, { header: true },
    { maxLines: null }, { maxLines: 1 }, { maxLines: 2.5 }, { maxLines: 5 }, { maxLines: "2" },
    { rows: 1, endings: "none", maxLines: 2 }, { maxLines: 2, delimiter: ";" },
  ]) {
    invoke.mockResolvedValueOnce({ ...file, bytes: 524288, layout: { ...layout, ...patch } });
    await expect(chooseCsv(owner)).rejects.toThrow();
  }
  const single = { ...file, bytes: 1, layout: { rows: 1, columns: 2, bom: false, endings: "none" } };
  invoke.mockResolvedValueOnce(single);
  expect(await chooseCsv(owner)).toEqual(single);
});

it("limits canonical addresses using the last logical record and column", () => {
  expect(csvArea("A1", layout)?.addresses).toEqual(["A1"]);
  expect(csvArea("C3:D4", layout)?.addresses).toEqual(["C3", "D3", "C4", "D4"]);
  const tall = { ...layout, rows: 4096, columns: 32 };
  const wide = { ...layout, rows: 2048, columns: 64 };
  expect(csvArea("AF4096", tall)?.addresses).toEqual(["AF4096"]);
  expect(csvArea("BE2029:BL2048", wide)?.addresses).toHaveLength(160);
  for (const range of ["a1", "A0", "1", "A1:A1", "A1:A5", "A1:E1", "A1: B2", "B2:A2", "A1\n"]) {
    expect(csvArea(range, layout)).toBeUndefined();
  }
  for (const range of ["A1:I1", "A1:A21", "BM1", "A2049"]) expect(csvArea(range, wide)).toBeUndefined();
});

it("never accepts an index override, cross-format review, source switch or a changed encoding", async () => {
  const { file, choice } = sample();
  for (const index of [0, 1.5, 2]) await expect(reviewCsv(owner, file, index, "A1")).rejects.toThrow();
  await expect(reviewCsv(owner, file, 1, "E1")).rejects.toThrow();
  expect(calls()).toEqual([]);
  for (const patch of [
    { review: crypto.randomUUID() }, { decision: file.context }, { decision: file.review }, { kind: "wordTable" },
    { width: 2 }, { height: 2 }, { range: "A1:C1" }, { layout: { ...layout, bom: false } },
    { layout: { ...layout, endings: "lf" } }, { layout: { ...layout, rows: 3 } }, { cells: [] },
  ]) {
    invoke.mockResolvedValueOnce({ ...choice, ...patch });
    await expect(reviewCsv(owner, file, 1, choice.range)).rejects.toThrow();
  }
});

it("checks cancellation and cleanup receipts instead of accepting data or stale contexts", async () => {
  const cancelled = { context: owner.context, kind: "csv", cancelled: true };
  invoke.mockResolvedValueOnce(cancelled);
  expect(await chooseCsv(owner)).toBeNull();
  for (const patch of [{ kind: "wordTable" }, { context: crypto.randomUUID() }, { name: "other.csv" }]) {
    invoke.mockResolvedValueOnce({ ...cancelled, ...patch });
    await expect(chooseCsv(owner)).rejects.toThrow();
  }
  const reply = { kind: "csv", context: owner.context, cleared: true };
  invoke.mockResolvedValueOnce({ ...reply, cells: [] }).mockResolvedValueOnce(reply);
  await expect(clearCsv(owner)).rejects.toThrow();
  await clearCsv(owner);
  await expect(clearCsv(owner, "unknown")).rejects.toThrow();
});

it("does not decorate, coerce or drop quoted, decimal, Han text or empty fields", () => {
  const values = [" A, B ", 'Say "Hi"', "南方", "07", "12.50", "", "", " " + "O'Neill"];
  const data: Cell[] = values.map((value, i) => ({ address: "B" + (i + 1), kind: value ? "text" : "blank", value }));
  expect(csvLiterals(data, data.map((c) => c.address)).map((c) => c.value)).toEqual(values);
  expect(csvLiterals(data.slice(5, 7), ["B6", "B7"]).every((c) => c.kind === "blank")).toBe(true);
});

it("blocks untrusted text, forged numbers, mismatched addresses and split markers", () => {
  const { cells } = sample();
  const verify = (list: Cell[]) => csvLiterals(list, ["B2", "C2", "D2"]);
  for (const value of [
    "=A1", "+cmd", " -1", "@x", "＋x", " \u200b", "abc\u202e", "a\u0000", "a\nb", "a\tb",
    "data:uri", "www.example", "app.dev", "a/b", "a\\b", "<b>", "漢".repeat(86), "  ", "",
  ]) {
    expect(() => verify([{ ...cells[0], value }, ...cells.slice(1)])).toThrow();
  }
  expect(() => verify([{ ...cells[0], kind: "number", value: "1" }, ...cells.slice(1)])).toThrow();
  expect(() => verify(cells.slice(1))).toThrow();
  expect(() => verify([cells[0], cells[0], cells[2]])).toThrow();
  for (const parts of [["a", "pi", "key"], ["pass", "wo", "rd"], ["12", "345", "678"]]) {
    expect(() => verify(cells.map<Cell>((c, i) => ({ ...c, kind: "text", value: parts[i] })))).toThrow();
  }
});

it("rejects a partial or over-budget range even when individual values are safe", () => {
  const data = Array.from({ length: 65 }, (_, i): Cell => ({
    address: "A" + (i + 1), kind: "text", value: "茶".repeat(85) + "A",
  }));
  const keys = data.map((c) => c.address);
  expect(csvLiterals(data.slice(0, 64), keys.slice(0, 64))).toHaveLength(64);
  expect(() => csvLiterals(data, keys)).toThrow();
  expect(() => csvLiterals(data.slice(0, 63), keys.slice(0, 64))).toThrow();
});

it("requires readiness and a fresh post-reveal authorization with the original decision", async () => {
  const { file, choice, ready, result, status, signal } = sample();
  for (const patch of [{ ready: false }, { cells: [] }, { expiresAtMs: ready.expiresAtMs - 1 }]) {
    invoke.mockResolvedValueOnce({ ...ready, ...patch });
    await expect(readCsv(owner, file, choice, signal)).rejects.toThrow();
  }
  expect(calls()).toEqual(["read", "read", "read"]);
  for (const patch of [{ decision: null }, { decision: crypto.randomUUID() }, { visible: false }, { path: "x" }]) {
    invoke.mockResolvedValueOnce(ready).mockResolvedValueOnce(result).mockResolvedValueOnce({ ...status, ...patch });
    await expect(readCsv(owner, file, choice, signal)).rejects.toThrow();
  }
  await expect(checkCsv(owner, file, undefined, true)).rejects.toThrow();
});

it("stops a late read or reveal without reissuing the previous approval", async () => {
  const { file, choice, ready, result } = sample();
  const before = new AbortController();
  before.abort();
  await expect(readCsv(owner, file, choice, before.signal)).rejects.toThrow();
  expect(calls()).toEqual([]);
  const during = new AbortController();
  invoke.mockImplementationOnce(async () => { during.abort(); return ready; });
  await expect(readCsv(owner, file, choice, during.signal)).rejects.toThrow();
  expect(calls()).toEqual(["read"]);
  const last = new AbortController();
  invoke.mockResolvedValueOnce(ready).mockImplementationOnce(async () => { last.abort(); return result; });
  await expect(readCsv(owner, file, choice, last.signal)).rejects.toThrow();
  expect(calls()).toEqual(["read", "read", "reveal"]);
});

it("rechecks all layout and range fields on release and refuses foreign keys", async () => {
  const { file, choice, ready, result, signal } = sample();
  for (const patch of [
    { layout: { ...layout, bom: false } }, { layout: { ...layout, columns: 3 } }, { decision: crypto.randomUUID() },
    { range: "A2:C2" }, { kind: "wordTable" }, { uri: "x" }, { header: "Plan" },
  ]) {
    invoke.mockResolvedValueOnce(ready).mockResolvedValueOnce({ ...result, ...patch });
    await expect(readCsv(owner, file, choice, signal)).rejects.toThrow();
  }
  expect(calls()).not.toContain("check");
});

it("requires the reviewed line limit on both approval and release", async () => {
  const { file, choice, ready, result, status, signal } = sample();
  const expanded: CsvLayout = { ...layout, maxLines: 2 };
  const selected = { ...file, layout: expanded };
  const approved = { ...choice, layout: expanded };
  const multiline = { ...result, layout: expanded, cells: result.cells.map((cell, i) =>
    i ? cell : { ...cell, value: "Red, blue\nPlum" }) };
  invoke.mockResolvedValueOnce(choice);
  await expect(reviewCsv(owner, selected, 1, choice.range)).rejects.toThrow();
  for (const changed of [layout, { ...layout, maxLines: 3 }, { ...layout, endings: "lf", maxLines: 2 }]) {
    invoke.mockResolvedValueOnce(ready).mockResolvedValueOnce({ ...multiline, layout: changed });
    await expect(readCsv(owner, selected, approved, signal)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(ready).mockResolvedValueOnce(multiline).mockResolvedValueOnce(status);
  expect(await readCsv(owner, selected, approved, signal)).toEqual(multiline.cells);
});

it("checks all physical lines, the combined field and adjacent cells without changing the cell count", () => {
  const validate = (a: string, b = "", limit = 4) => csvLiterals([
    { address: "A1", kind: "text", value: a },
    { address: "B1", kind: b ? "text" : "blank", value: b },
  ], ["A1", "B1"], limit);
  const label = 'North, west\nSay "Hi"\n07\n青山';
  expect(validate(label)[0].value).toBe(label);
  expect(() => validate(label, "", 3)).toThrow();
  for (const bad of ["A\n", "\nB", "A\n\nB", "A\n B\n  ", "a\rb", "a\r\nb", "A\n=1", "A\n -1",
    "A\nwww.site", "A\n+x", "A\nB\nC\nD\nE", "A\nB\u2067", "pass\ncode", "令\n牌", "a\n" + "山".repeat(85)]) {
    expect(() => validate(bad)).toThrow();
  }
  expect(() => validate("a\npi", "k\ney")).toThrow();
  expect(() => validate("12\n34", "56\n78")).toThrow();
});
