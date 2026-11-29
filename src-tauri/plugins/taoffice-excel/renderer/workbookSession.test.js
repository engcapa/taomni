// @vitest-environment node
import { initWasm } from "@betteroffice/xlsx";
import { unzipSync } from "fflate";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { afterEach, beforeAll, beforeEach, describe, expect, it } from "vitest";
import { WorkbookSession } from "./workbookSession.js";

const require = createRequire(import.meta.url);
const fixture = new URL("../../../../qa-ui-auto-tests/fixtures/taoffice/quarterly.xlsx", import.meta.url);
const original = readFileSync(fixture);
const sheetId = "sheet:0";
let session;

beforeAll(async () => {
  const engine = dirname(require.resolve("@betteroffice/xlsx"));
  await initWasm(readFileSync(join(engine, "generated", "xlsx_wasm_lean_bg.wasm")), { png: false });
});
beforeEach(() => { session = new WorkbookSession(original); });
afterEach(() => session.dispose());

function cell(row, column) {
  return session.view({ sheetId, row: 0, column: 0 }).cells.find((entry) => entry.row === row && entry.column === column);
}

describe("BetterOffice workbook session", () => {
  it("commits a rectangular range as one history operation and recalculates its dependents", () => {
    expect(session.describe().sheets.map((sheet) => sheet.name)).toEqual(["Totals", "Inventory"]);
    expect(cell(1, 2)).toMatchObject({ value: "24", input: "=B2*2" });
    const changed = session.apply({ revision: 0, sheetId, start: { row: 1, column: 1 }, inputs: [["15.5"], ["7"]] });
    expect(changed).toMatchObject({ revision: 1, identity: 1, canUndo: true });
    expect(cell(1, 2).value).toBe("31");
    expect(cell(2, 2).value).toBe("14");
    expect(session.move({ revision: 1, direction: "undo" })).toMatchObject({ revision: 2, identity: 0 });
    expect(cell(1, 2).value).toBe("24");
    expect(cell(2, 2).value).toBe("16");
    expect(session.move({ revision: 2, direction: "redo" })).toMatchObject({ revision: 3, identity: 1 });
    expect(cell(1, 2).value).toBe("31");
  });

  it("rejects a stale edit and protects table metadata as a batch", () => {
    expect(() => session.apply({ revision: 1, sheetId, start: { row: 1, column: 1 }, inputs: [["10"]] })).toThrow(/revision/);
    expect(() => session.apply({ revision: 0, sheetId, start: { row: 0, column: 1 }, inputs: [["Header"], ["10"]] })).toThrow(/heading/);
    expect(cell(0, 1).value).toBe("Q4");
    expect(cell(1, 1).value).toBe("12");
    expect(session.describe().revision).toBe(0);
  });

  it("reopens formatted, resized and frozen output while preserving workbook objects", () => {
    session.apply({ revision: 0, sheetId, start: { row: 1, column: 1 }, inputs: [["0.25"]] });
    session.format({ revision: 1, sheetId, start: { row: 1, column: 1 }, end: { row: 1, column: 1 }, format: "percent" });
    session.resize({ revision: 2, sheetId, first: 1, last: 1, width: 24 });
    session.freeze({ revision: 3, sheetId, frozen: true });
    const bytes = session.save({ revision: 4 });
    const baseParts = unzipSync(original);
    const candidate = unzipSync(bytes);
    for (const part of Object.keys(baseParts).filter((name) => /^xl\/(?:tables|charts|drawings)\//.test(name))) {
      expect(candidate[part]).toEqual(baseParts[part]);
    }
    const reopened = new WorkbookSession(bytes);
    try {
      const view = reopened.view({ sheetId, row: 0, column: 0 });
      expect(view).toMatchObject({ frozenRows: 1, frozenCols: 1 });
      expect(view.columnWidths[1]).toBeGreaterThan(view.columnWidths[2]);
      expect(view.cells.find(({ row, column }) => row === 1 && column === 1).value).toBe("25%");
      expect(view.cells.find(({ row, column }) => row === 2 && column === 1).value).toBe("8");
    } finally {
      reopened.dispose();
    }
  });
});
