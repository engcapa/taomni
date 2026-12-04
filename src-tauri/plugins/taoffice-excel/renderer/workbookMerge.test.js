// @vitest-environment node
import { initWasm } from "@betteroffice/xlsx";
import { unzipSync } from "fflate";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { afterEach, beforeAll, beforeEach, describe, expect, it } from "vitest";
import { planCellMerge, selectionMerged } from "./workbookMerge.js";
import { WorkbookSession } from "./workbookSession.js";

const require = createRequire(import.meta.url);
const original = readFileSync(new URL("../../../../qa-ui-auto-tests/fixtures/taoffice/quarterly.xlsx", import.meta.url));
const sheetId = "sheet:0";
let session;

beforeAll(async () => {
  const engine = dirname(require.resolve("@betteroffice/xlsx"));
  await initWasm(readFileSync(join(engine, "generated", "xlsx_wasm_lean_bg.wasm")), { png: false });
});
beforeEach(() => { session = new WorkbookSession(original); });
afterEach(() => session.dispose());

const blank = { start: { row: 20, column: 0 }, end: { row: 21, column: 2 } };
const merges = () => session.view({ sheetId, row: 0, column: 0 }).merges;

describe("workbook cell merge and decimal places", () => {
  it("plans merge, unmerge, empty and unsafe ranges without touching the grid", () => {
    const empty = [[{ value: { kind: "empty" } }, { value: { kind: "empty" } }]];
    const full = [[{ value: { kind: "empty" } }, { value: { kind: "text", value: "lost" } }]];
    const range = { start: { row: 0, column: 0 }, end: { row: 0, column: 1 } };
    expect(planCellMerge({ index: 0, ...range, merges: [], values: empty, blocked: false })).toEqual([{
      type: "mergeCells", sheet: 0, range: { start: { row: 0, col: 0 }, end: { row: 0, col: 1 } },
    }]);
    const one = { start: { row: 0, column: 0 }, end: { row: 0, column: 0 } };
    expect(planCellMerge({ index: 0, ...one, merges: [], values: [[{ value: { kind: "empty" } }]], blocked: false })).toEqual([]);
    expect(() => planCellMerge({ index: 0, ...range, merges: [], values: full, blocked: false })).toThrow(/upper-left/);
    expect(() => planCellMerge({ index: 0, ...range, merges: [], values: empty, blocked: true })).toThrow(/table/);
    const existing = { start: { row: 0, col: 0 }, end: { row: 1, col: 1 } };
    expect(planCellMerge({ index: 2, ...range, merges: [existing], values: [], blocked: true })).toEqual([
      { type: "unmergeCells", sheet: 2, range: existing }]);
    expect(selectionMerged([existing], { row: 1, column: 1 }, { row: 3, column: 3 })).toBe(true);
    expect(selectionMerged([existing], { row: 2, column: 0 }, { row: 3, column: 3 })).toBe(false);
  });

  it("merges a blank range in one undoable step, toggles it off and saves the merge", () => {
    const before = merges().length;
    const merged = session.mergeCells({ revision: 0, sheetId, ...blank });
    expect(merged).toMatchObject({ revision: 1, canUndo: true });
    expect(merges()).toHaveLength(before + 1);
    expect(merges().at(-1)).toMatchObject({ start: { row: 20, col: 0 }, end: { row: 21, col: 2 } });

    const bytes = session.save({ revision: 1 });
    const sheet = new TextDecoder().decode(unzipSync(bytes)["xl/worksheets/sheet1.xml"]);
    expect(sheet).toContain('<mergeCell ref="A21:C22"');

    expect(session.mergeCells({ revision: 1, sheetId, ...blank }).revision).toBe(2);
    expect(merges()).toHaveLength(before);
    expect(session.move({ revision: 2, direction: "undo" }).revision).toBe(3);
    expect(merges()).toHaveLength(before + 1);
    expect(session.move({ revision: 3, direction: "undo" }).revision).toBe(4);
    expect(merges()).toHaveLength(before);
  });

  it("refuses data loss, stale revisions and single cells without advancing history", () => {
    const filled = { start: { row: 0, column: 0 }, end: { row: 1, column: 1 } };
    expect(() => session.mergeCells({ revision: 0, sheetId, ...filled })).toThrow(/upper-left|table/);
    expect(() => session.mergeCells({ revision: 7, sheetId, ...blank })).toThrow();
    const single = { start: { row: 20, column: 0 }, end: { row: 20, column: 0 } };
    expect(session.mergeCells({ revision: 0, sheetId, ...single }).revision).toBe(0);
    expect(session.describe().revision).toBe(0);
  });

  it("merges across rows in one undo step and preserves each row's leading formula or text", () => {
    session.apply({ revision: 0, sheetId, start: blank.start, inputs: [["First"], ["=B2"]] });
    session.mergeCells({ revision: 1, sheetId, ...blank, mode: "across" });
    const xml = () => new TextDecoder().decode(unzipSync(session.save({ revision: session.revision }))["xl/worksheets/sheet1.xml"]);
    expect(xml()).toContain('<mergeCell ref="A21:C21"');
    expect(xml()).toContain('<mergeCell ref="A22:C22"');
    expect(xml()).toContain("<f>B2</f>");
    session.move({ revision: 2, direction: "undo" });
    expect(xml()).not.toMatch(/mergeCell ref="A2[12]:/);
    session.move({ revision: 3, direction: "redo" });
    expect(() => session.mergeCells({ revision: 4, sheetId, ...blank, mode: "cells" })).toThrow(/Unmerge/);
    session.mergeCells({ revision: 4, sheetId, ...blank, mode: "unmerge" });
    expect(xml()).not.toMatch(/mergeCell ref="A2[12]:/);
    expect(session.mergeCells({ revision: 5, sheetId, ...blank, mode: "unmerge" }).revision).toBe(5);
    session.apply({ revision: 5, sheetId, start: { row: 21, column: 1 }, inputs: [["Keep this"]] });
    expect(() => session.mergeCells({ revision: 6, sheetId, ...blank, mode: "across" })).toThrow(/first value/);
    expect(xml()).not.toMatch(/mergeCell ref="A2[12]:/);
  });

  it("saves, undoes and redoes centering together with the merge", () => {
    const target = { sheetId, start: { row: 5, column: 4 }, end: { row: 6, column: 6 } };
    session.apply({ revision: 0, sheetId, start: target.start, inputs: [["Heading"]] });
    session.mergeCells({ revision: 1, ...target, mode: "center" });
    const read = (book) => book.view({ sheetId, row: 0, column: 0 }).cells.find((c) => c.row === 5 && c.column === 4);
    expect(read(session).style.horizontalAlignment).toBe("center");
    const reopened = new WorkbookSession(session.save({ revision: 2 }));
    try {
      expect(read(reopened)).toMatchObject({ value: "Heading", style: { horizontalAlignment: "center" } });
      expect(reopened.view({ sheetId, row: 0, column: 0 }).merges).toContainEqual({
        start: { row: 5, col: 4 }, end: { row: 6, col: 6 },
      });
    } finally {
      reopened.dispose();
    }
    session.move({ revision: 2, direction: "undo" });
    expect(read(session).style?.horizontalAlignment).not.toBe("center");
    session.move({ revision: 3, direction: "redo" });
    expect(read(session).style.horizontalAlignment).toBe("center");
  });

  it("combines displayed values in row order and fills a split with the complete text", () => {
    const target = { sheetId, start: blank.start, end: { row: 21, column: 1 } };
    session.apply({ revision: 0, sheetId, start: target.start, inputs: [["North", ""], ["47", "Last"]] });
    session.mergeCells({ revision: 1, ...target, mode: "content" });
    const values = (book) => book.readBlock(sheetId, target.start, target.end).map((line) => line.map((cell) => cell.value));
    const text = { kind: "text", value: "North\n47\nLast" };
    expect(values(session)[0][0]).toEqual(text);
    session.mergeCells({ revision: 2, sheetId, start: target.start, end: target.start, mode: "fill" });
    const reopened = new WorkbookSession(session.save({ revision: 3 }));
    try {
      expect(values(reopened)).toEqual([[text, text], [text, text]]);
    } finally {
      reopened.dispose();
    }
    session.move({ revision: 3, direction: "undo" });
    expect(merges()).toContainEqual({ start: { row: 20, col: 0 }, end: { row: 21, col: 1 } });
    session.move({ revision: 4, direction: "undo" });
    expect(values(session)[1][0]).toEqual({ kind: "number", value: 47 });
  });

  it("protects formulas until confirmation and clears only the selected cells on regular merge", () => {
    const target = { sheetId, start: blank.start, end: { row: 20, column: 1 } };
    session.apply({ revision: 0, sheetId, start: target.start, inputs: [["=B2", "West"]] });
    const merge = (mode, confirmedRevision) => session.mergeCells({ revision: session.revision, ...target, mode, confirmedRevision });
    expect(merge("content")).toMatchObject({ state: { revision: 1 }, confirmation: "merge" });
    expect(() => merge("content", 0)).toThrow(/changed/);
    merge("content", 1);
    expect(merge("fill")).toMatchObject({ state: { revision: 2 }, confirmation: "unmerge" });
    merge("fill", 2);
    const [[origin, other]] = session.readBlock(sheetId, target.start, target.end);
    expect(origin.formula).toMatch(/B2/);
    expect(other.value.kind).toBe("empty");
    session.move({ revision: 3, direction: "undo" });
    session.move({ revision: 4, direction: "undo" });
    expect(session.readBlock(sheetId, target.start, target.end)[0][1].value.value).toBe("West");
  });

  it("keeps a lone numeric value numeric and refuses oversized combined text without editing", () => {
    const target = { sheetId, ...blank };
    session.apply({ revision: 0, sheetId, start: target.start, inputs: [["", "47"]] });
    session.mergeCells({ revision: 1, ...target, mode: "content" });
    expect(session.readBlock(sheetId, target.start, target.end)[0][0].value).toEqual({ kind: "number", value: 47 });
    session.move({ revision: 2, direction: "undo" });
    session.apply({ revision: 3, sheetId, start: target.start, inputs: [["a".repeat(17000), "b".repeat(17000)]] });
    expect(() => session.mergeCells({ revision: 4, ...target, mode: "content" })).toThrow(/32,767/);
    expect(session.revision).toBe(4);
  });

  it("centers across a page boundary while preserving cell addresses, style and formula", () => {
    const target = { sheetId, start: { row: 5, column: 10 }, end: { row: 6, column: 14 } };
    session.apply({ revision: 0, sheetId, start: target.start,
      inputs: [["First", "", "", "=B2", ""], ["Next row", "", "", "", ""]] });
    session.style({ revision: 1, ...target, field: "bold", value: true });
    session.style({ revision: 2, ...target, field: "horizontalAlignment", value: "centerContinuous" });
    const check = (book) => {
      const left = book.view({ sheetId, row: 0, column: 0 });
      const right = book.view({ sheetId, row: 0, column: 12 });
      const at = (page, row, column) => page.cells.find((cell) => cell.row === row && cell.column === column);
      expect(at(left, 5, 10)).toMatchObject({ value: "First", style: { bold: true, horizontalAlignment: "centerContinuous" } });
      expect(at(right, 5, 12)).toMatchObject({ value: "", centerAcross: { text: "First", origin: 10 } });
      expect(at(right, 5, 13).centerAcross).toMatchObject({ text: "12", origin: 13 });
      expect(at(right, 6, 14).centerAcross).toMatchObject({ text: "Next row", origin: 10 });
      expect(at(left, 5, 10).centerAcross.width).toBe(left.columnWidths[10] + left.columnWidths[11] + right.columnWidths[0]);
    };
    check(session);
    const bytes = session.save({ revision: 3 });
    const xml = new TextDecoder().decode(unzipSync(bytes)["xl/worksheets/sheet1.xml"]);
    expect(xml).not.toContain("<mergeCell");
    expect(xml).toContain("<f>B2</f>");
    const reopened = new WorkbookSession(bytes);
    try { check(reopened); } finally { reopened.dispose(); }
    session.move({ revision: 3, direction: "undo" });
    expect(session.view({ sheetId, row: 0, column: 0 }).cells.some((cell) => cell.centerAcross)).toBe(false);
  });

  it("adds and removes decimal places in one undoable format step", () => {
    const target = { sheetId, start: { row: 1, column: 1 }, end: { row: 1, column: 1 } };
    const text = () => session.view({ sheetId, row: 0, column: 0 }).cells.find((c) => c.row === 1 && c.column === 1).value;
    expect(text()).toBe("12");
    expect(session.format({ ...target, revision: 0, format: "increaseDecimal" }).revision).toBe(1);
    expect(text()).toBe("12.0");
    expect(session.format({ ...target, revision: 1, format: "decreaseDecimal" }).revision).toBe(2);
    expect(text()).toBe("12");
    expect(() => session.format({ ...target, revision: 2, format: "scientific" })).toThrow(/supported/);
    session.move({ revision: 2, direction: "undo" });
    expect(text()).toBe("12.0");
  });
});
