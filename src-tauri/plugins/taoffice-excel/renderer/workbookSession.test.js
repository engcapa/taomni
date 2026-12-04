// @vitest-environment node
import { initWasm } from "@betteroffice/xlsx";
import { strFromU8, strToU8, unzipSync, zipSync } from "fflate";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { afterEach, beforeAll, beforeEach, describe, expect, it } from "vitest";
import { WorkbookSession } from "./workbookSession.js";
import { COLUMNS, ROWS, XLSX_COLUMNS, XLSX_ROWS } from "./workbook.js";
import { workbookBandStats } from "./workbookBand.js";
import { createDocument } from "./createDocument.js";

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
  it("projects bounded windows throughout the XLSX grid during reference selection", () => {
    const extended = session.view({ sheetId, row: 32, column: 12, pointing: true });
    expect(extended.cells).toHaveLength(ROWS * COLUMNS);
    expect(extended.cells.find(({ row, column }) => row === 34 && column === 12).value).toBe("Beyond L");
    const corner = session.view({ sheetId, row: XLSX_ROWS - 1, column: XLSX_COLUMNS - 1, pointing: true });
    expect(corner.cells).toHaveLength(1);
    expect(corner.cells[0]).toMatchObject({ row: XLSX_ROWS - 1, column: XLSX_COLUMNS - 1, value: "" });
    expect(session.describe().revision).toBe(0);
  });

  it("counts text and formula results across a complete header selection", () => {
    const stats = (kind, index) => workbookBandStats(session, {
      revision: session.revision, sheetId, kind, first: index, last: index,
    });
    expect(stats("column", 1)).toEqual({ count: 4, numbers: 2, sum: 20 });
    expect(stats("row", 1)).toEqual({ count: 3, numbers: 2, sum: 36 });
    expect(stats("row", 34)).toEqual({ count: 2, numbers: 0, sum: 0 });
    expect(stats("column", 13)).toEqual({ count: 0, numbers: 0, sum: 0 });
  });

  it("clears offscreen cells as one undoable row or column and rejects a protected band atomically", () => {
    const value = (row, col) => session.handle.cell(0, row, col).input;
    const clear = (kind, index) => session.clearBand({ revision: session.revision, sheetId, kind, first: index, last: index });
    expect(() => clear("column", 1)).toThrow(/table heading/);
    expect(session.revision).toBe(0);
    expect(value(34, 1)).toBe("Next page");
    expect(value(34, 12)).toBe("Beyond L");
    clear("row", 34);
    expect(value(34, 1)).toBe("");
    expect(value(34, 12)).toBe("");
    const page = session.view({ sheetId, row: 32, column: 12 });
    expect(page.cells).toHaveLength(ROWS * COLUMNS);
    expect(page.cells.find((entry) => entry.row === 34 && entry.column === 12)?.value).toBe("");
    session.move({ revision: 1, direction: "undo" });
    expect(value(34, 1)).toBe("Next page");
    expect(value(34, 12)).toBe("Beyond L");
    clear("column", 12);
    expect(value(34, 1)).toBe("Next page");
    expect(value(34, 12)).toBe("");
    expect(clear("column", 12).revision).toBe(3);
    expect(session.view({ sheetId, row: 0, column: 12 }).usedEnd).toEqual({ row: 34, column: 2 });
  });

  it("formats a whole selection in one history step and preserves formula and workbook parts", () => {
    const target = { sheetId, start: { row: 1, column: 1 }, end: { row: 1, column: 2 } };
    const patch = (revision, field, value) => session.style({ ...target, revision, field, value });
    expect(cell(1, 1).style).toBeUndefined();
    expect(patch(0, "horizontalAlignment", "center")).toMatchObject({ revision: 1, canUndo: true });
    expect(patch(1, "horizontalAlignment", "center").revision).toBe(1);
    expect(patch(1, "fillColor", "#ffe27a").revision).toBe(2);
    expect(patch(2, "textColor", "#d9363e").revision).toBe(3);
    expect(cell(1, 1).style).toMatchObject({ horizontalAlignment: "center", textColor: "#d9363e", fillColor: "#ffe27a" });
    expect(cell(1, 2)).toMatchObject({ input: "=B2*2", value: "24", style: cell(1, 1).style });
    expect(cell(2, 1).style).toBeUndefined();

    expect(session.move({ revision: 3, direction: "undo" }).revision).toBe(4);
    expect(cell(1, 1).style.textColor).toBeUndefined();
    expect(cell(1, 2).style.textColor).toBeUndefined();
    session.move({ revision: 4, direction: "redo" });
    const bytes = session.save({ revision: 5 });
    const parts = unzipSync(bytes);
    const baseline = unzipSync(original);
    expect(parts["xl/tables/table1.xml"]).toEqual(baseline["xl/tables/table1.xml"]);
    expect(parts["xl/theme/theme1.xml"]).toEqual(baseline["xl/theme/theme1.xml"]);
    expect(parts["xl/styles.xml"]).not.toEqual(baseline["xl/styles.xml"]);

    const reopened = new WorkbookSession(bytes);
    try {
      const view = () => reopened.view({ sheetId, row: 0, column: 0 }).cells;
      expect(view().find(({ row, column }) => row === 1 && column === 2)).toMatchObject({
        formula: "B2*2", value: "24", style: { horizontalAlignment: "center", textColor: "#d9363e", fillColor: "#ffe27a" },
      });
      reopened.style({ ...target, revision: 0, field: "fillColor", value: null });
      const cleared = view().find(({ row, column }) => row === 1 && column === 2).style;
      expect(cleared.fillColor).toBeUndefined();
      expect(cleared.textColor).toBe("#d9363e");
      expect(cleared.horizontalAlignment).toBe("center");
    } finally {
      reopened.dispose();
    }
  });

  it("applies font family, size, emphasis, and wrapping across a range and survives save/reopen", () => {
    const target = { sheetId, start: { row: 1, column: 1 }, end: { row: 1, column: 2 } };
    const patch = (revision, field, value) => session.style({ ...target, revision, field, value });
    expect(session.describe().defaultStyle).toEqual({ fontFamily: "Calibri", fontSize: 11 });
    expect(patch(0, "fontFamily", "Arial").revision).toBe(1);
    expect(patch(1, "fontSize", 14).revision).toBe(2);
    expect(patch(2, "bold", true).revision).toBe(3);
    expect(patch(3, "italic", true).revision).toBe(4);
    expect(patch(4, "strikethrough", true).revision).toBe(5);
    expect(patch(5, "textWrapping", "wrap").revision).toBe(6);
    expect(cell(1, 1).style).toMatchObject({
      fontFamily: "Arial", fontSize: 14, bold: true, italic: true, strikethrough: true, textWrapping: "wrap",
    });
    expect(cell(2, 1).style).toBeUndefined();

    expect(session.move({ revision: 6, direction: "undo" }).revision).toBe(7);
    expect(cell(1, 1).style.textWrapping).toBeUndefined();
    expect(session.move({ revision: 7, direction: "redo" }).revision).toBe(8);
    const bytes = session.save({ revision: 8 });
    const parts = unzipSync(bytes);
    const baseline = unzipSync(original);
    expect(parts["xl/tables/table1.xml"]).toEqual(baseline["xl/tables/table1.xml"]);

    const reopened = new WorkbookSession(bytes);
    try {
      const b2 = reopened.view({ sheetId, row: 0, column: 0 }).cells.find(({ row, column }) => row === 1 && column === 1);
      const c2 = reopened.view({ sheetId, row: 0, column: 0 }).cells.find(({ row, column }) => row === 1 && column === 2);
      expect(b2.style).toMatchObject({
        fontFamily: "Arial", fontSize: 14, bold: true, italic: true, strikethrough: true, textWrapping: "wrap",
      });
      expect(c2).toMatchObject({ formula: "B2*2", value: "24", style: b2.style });
      expect(reopened.view({ sheetId, row: 0, column: 0 }).cells.find(({ row, column }) => row === 2 && column === 1).style).toBeUndefined();
    } finally {
      reopened.dispose();
    }
  });

  it("rejects malformed or stale style requests before writing the selected range", () => {
    const target = { sheetId, revision: 0, start: { row: 1, column: 1 }, end: { row: 1, column: 2 } };
    expect(() => session.style({ ...target, field: "fillColor", value: "url(example)" })).toThrow(/six-digit color/);
    expect(() => session.style({ ...target, field: "horizontalAlignment", value: "justify" })).toThrow(/alignment/);
    expect(() => session.style({ ...target, revision: 1, field: "textColor", value: "#d9363e" })).toThrow(/revision/);
    expect(session.describe().revision).toBe(0);
    expect(cell(1, 1).style).toBeUndefined();
    expect(cell(1, 2).style).toBeUndefined();
  });

  it("applies bottom, outside, all and no borders to their intended cells and round-trips previous formatting", () => {
    const target = { sheetId, start: { row: 1, column: 1 }, end: { row: 2, column: 2 } };
    const edges = (row, column) => Object.entries(cell(row, column).style?.borders ?? {})
      .filter(([, edge]) => edge).map(([side]) => side).sort();
    const border = (revision, value) => session.style({ ...target, revision, field: "border", value });
    session.style({ ...target, revision: 0, field: "fillColor", value: "#ffe27a" });
    expect(border(1, "bottom").revision).toBe(2);
    expect(edges(1, 1)).toEqual([]);
    expect(edges(2, 1)).toEqual(["bottom"]);
    expect(edges(2, 2)).toEqual(["bottom"]);
    expect(border(2, "outer").revision).toBe(3);
    expect(edges(1, 1)).toEqual(["left", "top"]);
    expect(edges(1, 2)).toEqual(["right", "top"]);
    expect(edges(2, 1)).toEqual(["bottom", "left"]);
    expect(edges(2, 2)).toEqual(["bottom", "right"]);
    expect(edges(1, 0)).toEqual([]);
    expect(border(3, "all").revision).toBe(4);
    expect(edges(1, 2)).toEqual(["bottom", "left", "right", "top"]);
    expect(border(4, "none").revision).toBe(5);
    expect(edges(1, 2)).toEqual([]);
    expect(edges(2, 1)).toEqual([]);
    expect(border(5, "none").revision).toBe(5);
    expect(session.move({ revision: 5, direction: "undo" }).revision).toBe(6);
    expect(edges(1, 2)).toEqual(["bottom", "left", "right", "top"]);
    expect(session.move({ revision: 6, direction: "redo" }).revision).toBe(7);
    expect(edges(1, 2)).toEqual([]);
    expect(session.move({ revision: 7, direction: "undo" }).revision).toBe(8);
    expect(session.move({ revision: 8, direction: "undo" }).revision).toBe(9);

    const bytes = session.save({ revision: 9 });
    const parts = unzipSync(bytes);
    const originalParts = unzipSync(original);
    expect(parts["xl/tables/table1.xml"]).toEqual(originalParts["xl/tables/table1.xml"]);
    expect(parts["xl/worksheets/sheet2.xml"]).toEqual(originalParts["xl/worksheets/sheet2.xml"]);
    const reopened = new WorkbookSession(bytes);
    try {
      const { cells } = reopened.view({ sheetId, row: 0, column: 0 });
      expect(cells.find(({ row, column }) => row === 1 && column === 2)).toMatchObject({
        formula: "B2*2", value: "24", style: { fillColor: "#ffe27a", borders: {
          top: { style: "Thin" }, right: { style: "Thin" }, bottom: null, left: null,
        } },
      });
      expect(cells.find(({ row, column }) => row === 2 && column === 2)).toMatchObject({
        formula: "B3*2", value: "16", style: { fillColor: "#ffe27a", borders: { bottom: { style: "Thin" } } },
      });
      expect(cells.find(({ row, column }) => row === 1 && column === 0).style).toBeUndefined();
    } finally {
      reopened.dispose();
    }
  });

  it("adds styles to a blank workbook in one reversible border action", () => {
    session.dispose();
    session = new WorkbookSession(createDocument("xlsx"));
    const range = { sheetId, start: { row: 1, column: 1 }, end: { row: 1, column: 2 }, field: "border" };
    const blueDotted = { style: "Dotted", color: { Rgb: "#2f6fed" } };
    const line = { style: "dotted", color: "#2f6fed" };
    expect(session.style({ ...range, value: { preset: "none", ...line }, revision: 0 }).revision).toBe(0);
    expect(session.style({ ...range, value: { preset: "outer", ...line }, revision: 0 }).revision).toBe(1);
    expect(cell(1, 2).style.borders.right).toEqual(blueDotted);
    expect(session.move({ revision: 1, direction: "undo" }).revision).toBe(2);
    expect(cell(1, 2).style).toBeUndefined();
    expect(session.move({ revision: 2, direction: "redo" }).revision).toBe(3);
    const reopened = new WorkbookSession(session.save({ revision: 3 }));
    try {
      const c2 = reopened.view({ sheetId, row: 0, column: 0 }).cells.find(({ row, column }) => row === 1 && column === 2);
      expect(c2).toMatchObject({ value: "", style: { borders: { right: blueDotted } } });
    } finally {
      reopened.dispose();
    }
  });

  it("changes border color and line style across a range in one recorded action", () => {
    const range = { sheetId, start: { row: 1, column: 1 }, end: { row: 2, column: 2 } };
    const border = (revision, options) => session.style({ ...range, revision, field: "border", value: { preset: "outer", ...options } });
    const redDashed = { style: "Dashed", color: { Rgb: "#d9363e" } };
    const blueDouble = { style: "Double", color: { Rgb: "#2f6fed" } };
    const automatic = { style: "Double", color: null };
    session.style({ ...range, revision: 0, field: "fillColor", value: "#ffe27a" });
    expect(border(1, { style: "dashed", color: "#d9363e" }).revision).toBe(2);
    expect(border(2, { style: "double", color: "#2f6fed" }).revision).toBe(3);
    expect(border(3, { style: "double", color: "#2f6fed" }).revision).toBe(3);
    expect(cell(1, 1).style.borders.top).toEqual(blueDouble);
    expect(cell(2, 2).style.borders.right).toEqual(blueDouble);
    expect(border(3, { style: "double", color: null }).revision).toBe(4);
    expect(cell(1, 1).style.borders.top).toEqual(automatic);
    expect(cell(2, 2).style.borders.right).toEqual(automatic);
    expect(session.move({ revision: 4, direction: "undo" }).revision).toBe(5);
    expect(cell(1, 1).style.borders.top).toEqual(blueDouble);
    expect(cell(2, 2).style.borders.right).toEqual(blueDouble);
    expect(session.move({ revision: 5, direction: "undo" }).revision).toBe(6);
    expect(cell(1, 1).style.borders.top).toEqual(redDashed);
    expect(cell(2, 2).style.borders.right).toEqual(redDashed);
    expect(session.move({ revision: 6, direction: "redo" }).revision).toBe(7);

    const reopened = new WorkbookSession(session.save({ revision: 7 }));
    try {
      const { cells } = reopened.view({ sheetId, row: 0, column: 0 });
      expect(cells.find(({ row, column }) => row === 1 && column === 2)).toMatchObject({
        formula: "B2*2", value: "24", style: {
          fillColor: "#ffe27a", borders: { top: blueDouble, right: blueDouble, left: null, bottom: null },
        },
      });
      expect(cells.find(({ row, column }) => row === 2 && column === 2)).toMatchObject({
        formula: "B3*2", value: "16", style: { borders: { bottom: blueDouble } },
      });
      expect(cells.find(({ row, column }) => row === 1 && column === 0).style).toBeUndefined();
    } finally {
      reopened.dispose();
    }
  });

  it("writes single underline and vertical alignment without replacing other font or cell properties", () => {
    const stylesPath = "xl/styles.xml";
    const sheetPath = "xl/worksheets/sheet1.xml";
    const files = unzipSync(original);
    files[stylesPath] = strToU8(strFromU8(files[stylesPath]).replace("</font>", '<vertAlign val="superscript"/></font>'));
    files[sheetPath] = strToU8(strFromU8(files[sheetPath]).replace('<row r="2"', '<row r="2" ht="38" customHeight="1"'));
    session.dispose();
    session = new WorkbookSession(zipSync(files));
    const target = { sheetId, start: { row: 1, column: 1 }, end: { row: 1, column: 2 } };
    const patch = (revision, field, value) => session.style({ ...target, revision, field, value });
    expect(patch(0, "verticalAlignment", "bottom").revision).toBe(0);
    expect(patch(0, "underline", true).revision).toBe(1);
    expect(patch(1, "underline", true).revision).toBe(1);
    expect(patch(1, "verticalAlignment", "middle").revision).toBe(2);
    expect(session.view({ sheetId, row: 0, column: 0 }).rowHeights[1]).toBeGreaterThan(40);
    expect(cell(1, 1).style).toMatchObject({ underline: true, verticalAlignment: "middle" });
    expect(cell(1, 2)).toMatchObject({ formula: "B2*2", value: "24", style: cell(1, 1).style });
    expect(cell(2, 1).style).toBeUndefined();

    const saved = unzipSync(session.save({ revision: 2 }));
    for (const [path, bytes] of Object.entries(files)) {
      if (path !== stylesPath && path !== sheetPath) expect(saved[path]).toEqual(bytes);
    }
    expect(strFromU8(saved[stylesPath])).toContain('<scheme val="minor"/><vertAlign val="superscript"/><u/>');
    expect(strFromU8(saved[sheetPath])).toContain("<f>B2*2</f><v>24</v>");
    expect(patch(2, "underline", false).revision).toBe(3);
    expect(cell(1, 1).style).toEqual({ verticalAlignment: "middle" });
    expect(session.move({ revision: 3, direction: "undo" }).revision).toBe(4);
    expect(cell(1, 2).style).toMatchObject({ underline: true, verticalAlignment: "middle" });
    expect(session.move({ revision: 4, direction: "redo" }).revision).toBe(5);
    expect(cell(1, 2).style).toEqual({ verticalAlignment: "middle" });
  });

  it("formats multiple blank rows in an Explorer-created workbook that has no styles part", () => {
    session.dispose();
    session = new WorkbookSession(createDocument("xlsx"));
    const target = { sheetId, start: { row: 1, column: 1 }, end: { row: 2, column: 2 } };
    expect(session.style({ ...target, revision: 0, field: "underline", value: true }).revision).toBe(1);
    expect(session.style({ ...target, revision: 1, field: "verticalAlignment", value: "top" }).revision).toBe(2);
    expect(session.apply({ sheetId, revision: 2, start: target.start, inputs: [["12", "=B2*2"]] }).revision).toBe(3);
    const reopened = new WorkbookSession(session.save({ revision: 3 }));
    try {
      const { cells } = reopened.view({ sheetId, row: 0, column: 0 });
      expect(cells.find(({ row, column }) => row === 1 && column === 2)).toMatchObject({
        formula: "B2*2", value: "24", style: { underline: true, verticalAlignment: "top" },
      });
      expect(cells.find(({ row, column }) => row === 2 && column === 2)).toMatchObject({
        value: "", style: { underline: true, verticalAlignment: "top" },
      });
    } finally {
      reopened.dispose();
    }
  });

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

  it("creates a real named table on a selected range in one history operation", () => {
    const inventory = session.describe().sheets[1].sheetId;
    const request = { sheetId: inventory, start: { row: 0, column: 0 }, end: { row: 1, column: 1 }, name: "RegionData" };
    expect(() => session.createTable({ ...request, revision: 0, name: "B4" })).toThrow(/table name/);
    expect(session.describe().revision).toBe(0);
    const view = (workbook) => workbook.view({ sheetId: inventory, row: 0, column: 0 });
    const created = session.createTable({ ...request, revision: 0 });
    expect(created).toMatchObject({ name: "RegionData", state: { revision: 1, canUndo: true } });
    expect(view(session).tableFilters).toMatchObject([{ name: "RegionData", range: "A1:B2", editable: true }]);
    expect(() => session.createTable({ ...request, revision: 1, name: "SecondTable" })).toThrow(/overlap/);
    session.move({ revision: 1, direction: "undo" });
    expect(view(session).tableFilters).toEqual([]);
    session.move({ revision: 2, direction: "redo" });
    const bytes = session.save({ revision: 3 });
    const parts = unzipSync(bytes);
    expect(parts["xl/tables/table1.xml"]).toEqual(unzipSync(original)["xl/tables/table1.xml"]);
    const table = new TextDecoder().decode(parts["xl/tables/table2.xml"]);
    expect(table).toContain('displayName="RegionData" ref="A1:B2"');
    expect(table).toContain('name="Available"');
    const reopened = new WorkbookSession(bytes);
    try {
      expect(view(reopened).tableFilters).toMatchObject([{ name: "RegionData", range: "A1:B2" }]);
      expect(view(reopened).cells.find(({ row, column }) => row === 1 && column === 1).typedValue).toEqual({ kind: "bool", value: true });
    } finally {
      reopened.dispose();
    }
  });

  it("creates, refreshes, and saves an Excel pivot with linked caches and reversible summary values", () => {
    const inventory = session.describe().sheets[1].sheetId;
    const start = { row: 0, column: 4 };
    const end = { row: 4, column: 5 };
    const view = (workbook) => workbook.view({ sheetId: inventory, row: 0, column: 0 });
    const find = (workbook, row, column) => view(workbook).cells.find((cell) => cell.row === row && cell.column === column);
    session.apply({ revision: 0, sheetId: inventory, start, inputs: [
      ["Region", "Amount"], ["East", "10"], ["West", "8"], ["East", "12"], ["North", "4"],
    ] });
    session.createTable({ revision: 1, sheetId: inventory, start, end, name: "SalesData" });
    const request = { sheetId: inventory, start, end };
    expect(session.pivotOptions({ ...request, revision: 2 })).toEqual({ headers: ["Region", "Amount"], destination: "H1", source: "E1:F5" });
    expect(() => session.createPivot({ ...request, revision: 2, group: 0, value: 1, destination: "A1" })).toThrow(/existing worksheet data/);
    session.createPivot({ ...request, revision: 2, group: 0, value: 1, destination: "H1" });
    const [pivot] = view(session).pivots;
    expect(pivot).toMatchObject({ path: "xl/pivotTables/pivotTable1.xml", name: "PivotTable1", source: { group: 0, value: 1 } });
    expect(find(session, 1, 7).value).toBe("East");
    expect(find(session, 1, 8)).toMatchObject({ value: "22", tableMetadata: true });
    session.apply({ revision: 3, sheetId: inventory, start: { row: 1, column: 5 }, inputs: [["30"]] });
    expect(find(session, 1, 8).value).toBe("22");
    session.refreshPivot({ revision: 4, sheetId: inventory, path: pivot.path });
    expect(find(session, 1, 8).value).toBe("42");
    expect(find(session, 4, 8).value).toBe("54");
    session.move({ revision: 5, direction: "undo" });
    expect(find(session, 1, 8).value).toBe("22");
    session.move({ revision: 6, direction: "redo" });
    const bytes = session.save({ revision: 7 });
    const parts = unzipSync(bytes);
    const decode = (part) => new TextDecoder().decode(parts[part]);
    expect(decode("xl/pivotCache/pivotCacheDefinition1.xml")).toContain('worksheetSource ref="E1:F5" sheet="Inventory"');
    expect(decode("xl/pivotCache/pivotCacheRecords1.xml")).toContain('count="4"');
    expect(decode(pivot.path)).toContain('fld="1" subtotal="sum"');
    expect(decode("xl/_rels/workbook.xml.rels")).toContain('Target="pivotCache/pivotCacheDefinition1.xml"');
    expect(parts["xl/tables/table1.xml"]).toEqual(unzipSync(original)["xl/tables/table1.xml"]);
    const reopened = new WorkbookSession(bytes);
    try {
      expect(find(reopened, 1, 8).value).toBe("42");
      reopened.apply({ revision: 0, sheetId: inventory, start: { row: 1, column: 5 }, inputs: [["3"]] });
      reopened.refreshPivot({ revision: 1, sheetId: inventory, path: pivot.path });
      expect(find(reopened, 1, 8).value).toBe("15");
    } finally {
      reopened.dispose();
    }
  });

  it("translates relative and mixed references in a copied rectangle and undoes the paste as one edit", () => {
    const formula = "B2+$B$2+B$2+$B2";
    session.pasteSelection({
      revision: 0, sheetId, start: { row: 2, column: 5 },
      copy: {
        origin: { row: 1, column: 4 },
        inputs: [[{ formula }, { value: { kind: "text", value: "0012" } }]],
      },
    });
    expect(cell(2, 5).input).toBe("=C3+$B$2+C$2+$B3");
    expect(cell(2, 6).typedValue).toEqual({ kind: "text", value: "0012" });
    session.move({ revision: 1, direction: "undo" });
    expect(cell(2, 5).input).toBe("");
    expect(cell(2, 6).value).toBe("");
  });

  it("moves cut values and verbatim formulas in one undoable edit while clearing non-overlapping source cells", () => {
    const formula = "B2+C2";
    session.apply({ revision: 0, sheetId, start: { row: 1, column: 4 }, inputs: [["10", "=" + formula]] });
    const cutCopy = {
      origin: { row: 1, column: 4 },
      inputs: [[{ value: { kind: "number", value: 10 } }, { formula }]],
      cut: { sheetId, start: { row: 1, column: 4 }, end: { row: 1, column: 5 } },
    };
    session.pasteSelection({ revision: 1, sheetId, start: { row: 1, column: 5 }, copy: cutCopy });
    expect(cell(1, 4).value).toBe("");
    expect(cell(1, 5).value).toBe("10");
    expect(cell(1, 6).input).toBe("=" + formula);
    session.move({ revision: 2, direction: "undo" });
    expect(cell(1, 4).value).toBe("10");
    expect(cell(1, 5).input).toBe("=" + formula);
    expect(cell(1, 6).input).toBe("");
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

  it("replaces matching text without modifying protected headings, formula cells or numbers", () => {
    const find = { revision: 0, sheetId, query: "keyboard" };
    const found = session.findNext({ ...find, cursor: { row: 0, column: 0 } });
    expect(found.a1).toBe("A2");
    expect(session.findNext({ ...find, cursor: { row: 1, column: 1 } }).a1).toBe("A2");
    expect(session.findNext({ ...find, query: "No matching cell", cursor: { row: 0, column: 0 } })).toBeNull();
    const result = session.replaceText({ ...find, replacement: "Mouse" });
    expect(result.replaced).toBe(1);
    expect(cell(1, 0).value).toBe("Mouse");
    expect(cell(1, 1).input).toBe("12");
    expect(cell(1, 2).input).toBe("=B2*2");
    expect(session.replaceText({ revision: 1, sheetId, query: "Product", replacement: "Name" }).replaced).toBe(0);
    expect(cell(0, 0).value).toBe("Product");
    session.move({ revision: 1, direction: "undo" });
    expect(cell(1, 0).value).toBe("Keyboard");
  });

  it("finds the next matching column and row before wrapping to the first match", () => {
    session.apply({ revision: 0, sheetId, start: { row: 1, column: 4 },
      inputs: [["Memo", "memo"], ["Memo", ""]] });
    const find = { revision: 1, sheetId, query: "memo" };
    expect(session.findNext({ ...find, cursor: { row: 1, column: 4 } }).a1).toBe("F2");
    expect(session.findNext({ ...find, cursor: { row: 1, column: 5 } }).a1).toBe("E3");
    expect(session.findNext({ ...find, cursor: { row: 2, column: 4 } }).a1).toBe("E2");
  });

  it("filters an existing table and preserves other workbook parts on save and reopen", () => {
    const view = (workbook) => workbook.view({ sheetId, row: 0, column: 0 });
    const [table] = view(session).tableFilters;
    expect(table).toMatchObject({ editable: true, name: "QuarterlyTotals", range: "A1:C3" });
    const filter = { sheetId, tableKey: table.key, column: 0 };
    expect(session.filterValues({ ...filter, revision: 0 })).toEqual({ values: ["Keyboard", "Monitor"], current: null });
    session.applyColumnFilter({ ...filter, revision: 0, selected: ["Monitor"] });
    expect(view(session).hiddenRows).toEqual([1]);
    session.move({ revision: 1, direction: "undo" });
    expect(view(session).hiddenRows).toEqual([]);
    session.move({ revision: 2, direction: "redo" });
    expect(view(session).hiddenRows).toEqual([1]);

    const saved = session.save({ revision: 3 });
    const base = unzipSync(original);
    const candidate = unzipSync(saved);
    for (const part of ["xl/worksheets/sheet2.xml", "xl/worksheets/_rels/sheet1.xml.rels"]) {
      expect(candidate[part]).toEqual(base[part]);
    }
    const tableXml = new TextDecoder().decode(candidate[table.key]);
    expect(tableXml).toContain('<filterColumn colId="0"><filters><filter val="Monitor"/></filters></filterColumn>');
    expect(tableXml).toContain('<tableColumn id="1" name="Product"/>');
    const reopened = new WorkbookSession(saved);
    try {
      expect(view(reopened).hiddenRows).toEqual([1]);
      expect(reopened.filterValues({ ...filter, revision: 0 }).current).toEqual(["Monitor"]);
      reopened.applyColumnFilter({ ...filter, revision: 0, selected: null });
      expect(view(reopened).hiddenRows).toEqual([]);
    } finally {
      reopened.dispose();
    }
  });

  it("filters complete rows, undoes a column criterion, and reopens the saved criteria", () => {
    const sheetId = "sheet:1";
    const first = { row: 0, column: 0 };
    const last = { row: 3, column: 2 };
    const view = (workbook) => workbook.view({ sheetId, ...first });
    session.apply({ revision: 0, sheetId, start: { row: 2, column: 0 }, inputs: [["Paris", "TRUE"], ["Berlin", "FALSE"]] });
    session.toggleFilter({ revision: 1, sheetId, start: first, end: last });
    expect(session.filterValues({ revision: 2, sheetId, column: 0 })).toEqual({
      current: null, values: ["上海", "Paris", "Berlin"],
    });
    expect(() => session.applyColumnFilter({ revision: 2, sheetId, column: 0, selected: ["not in column"] })).toThrow();
    session.applyColumnFilter({ revision: 2, sheetId, column: 0, selected: ["上海", "Berlin"] });
    expect(view(session).hiddenRows).toEqual([2]);
    session.applyColumnFilter({ revision: 3, sheetId, column: 1, selected: ["TRUE"] });
    expect(view(session).hiddenRows).toEqual([2, 3]);
    session.move({ revision: 4, direction: "undo" });
    expect(view(session).hiddenRows).toEqual([2]);
    session.move({ revision: 5, direction: "redo" });
    expect(view(session).hiddenRows).toEqual([2, 3]);
    const saved = session.save({ revision: 6 });
    const parts = unzipSync(saved);
    const xml = new TextDecoder().decode(parts["xl/worksheets/sheet2.xml"]);
    expect(xml).toContain('<autoFilter ref="A1:C4"><filterColumn colId="0"><filters><filter val="上海"/>');
    expect(xml).toContain('<filterColumn colId="1"><filters><filter val="TRUE"/></filters></filterColumn>');
    expect(parts["xl/tables/table1.xml"]).toEqual(unzipSync(original)["xl/tables/table1.xml"]);
    const reopened = new WorkbookSession(saved);
    try {
      expect(view(reopened).hiddenRows).toEqual([2, 3]);
      expect(reopened.filterValues({ revision: 0, sheetId, column: 0 }).current).toEqual(["上海", "Berlin"]);
      reopened.applyColumnFilter({ revision: 0, sheetId, column: 1, selected: null });
      expect(view(reopened).hiddenRows).toEqual([2]);
      reopened.toggleFilter({ revision: 1, sheetId, start: first, end: first });
      expect(view(reopened).hiddenRows).toEqual([]);
      expect(new TextDecoder().decode(unzipSync(reopened.save({ revision: 2 }))["xl/workbook.xml"])).not.toContain("_FilterDatabase");
    } finally {
      reopened.dispose();
    }
  });

  it("refuses a worksheet AutoFilter on top of a structured table without advancing history", () => {
    const start = { row: 0, column: 0 };
    expect(() => session.toggleFilter({ revision: 0, sheetId, start, end: { row: 2, column: 2 } }))
      .toThrow(/overlaps a table/);
    expect(session.describe()).toMatchObject({ revision: 0, canUndo: false, canRedo: false });
  });

  it("tracks a filter criterion that changes metadata without altering a manually hidden row", () => {
    const sheetId = "sheet:1";
    const part = "xl/worksheets/sheet2.xml";
    const parts = unzipSync(original);
    const xml = new TextDecoder().decode(parts[part]);
    parts[part] = new TextEncoder().encode(xml.replace('<row r="2"', '<row r="2" hidden="1"'));
    const workbook = new WorkbookSession(zipSync(parts));
    const start = { row: 0, column: 0 };
    const values = (revision) => workbook.filterValues({ revision, sheetId, column: 0 }).current;
    try {
      workbook.apply({ revision: 0, sheetId, start: { row: 2, column: 0 }, inputs: [["Paris"]] });
      workbook.toggleFilter({ revision: 1, sheetId, start, end: start });
      workbook.applyColumnFilter({ revision: 2, sheetId, column: 0, selected: ["Paris"] });
      expect(values(3)).toEqual(["Paris"]);
      workbook.move({ revision: 3, direction: "undo" });
      expect(values(4)).toBeNull();
      expect(workbook.view({ sheetId, ...start }).hiddenRows).toEqual([1]);
      workbook.move({ revision: 4, direction: "redo" });
      expect(values(5)).toEqual(["Paris"]);
      workbook.applyColumnFilter({ revision: 5, sheetId, column: 0, selected: null });
      expect(values(6)).toBeNull();
      expect(workbook.view({ sheetId, ...start }).hiddenRows).toEqual([1]);
    } finally {
      workbook.dispose();
    }
  });
});
