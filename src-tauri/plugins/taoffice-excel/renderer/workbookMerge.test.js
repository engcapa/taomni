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
