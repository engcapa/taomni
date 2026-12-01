// @vitest-environment node
import { initWasm } from "@betteroffice/xlsx";
import { strFromU8, strToU8, unzipSync, zipSync } from "fflate";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { beforeAll, expect, it } from "vitest";
import { WorkbookSession } from "./workbookSession.js";
import { sortedFormula } from "./workbookSortReferences.js";

const fixture = readFileSync("qa-ui-auto-tests/fixtures/taoffice/quarterly.xlsx");
const require = createRequire(import.meta.url);
const target = { row: 1, column: 1 };
const sort = { sheetId: "sheet:0", start: target, end: target, cursor: target, direction: "ascending", keyColumn: 1 };
const cell = (book, row, column, sheetId = "sheet:0") =>
  book.view({ sheetId, row: 0, column: 0 }).cells.find((value) => value.row === row && value.column === column);

beforeAll(async () => {
  const engine = dirname(require.resolve("@betteroffice/xlsx"));
  await initWasm(readFileSync(join(engine, "generated", "xlsx_wasm_lean_bg.wasm")), { png: false });
});

it("sorts table data rows, remaps outside references and preserves the totals and styles", () => {
  const parts = unzipSync(fixture);
  const update = (name, change) => { parts[name] = strToU8(change(strFromU8(parts[name]))); };
  update("xl/worksheets/sheet1.xml", (xml) => xml
    .replace('<c r="A2" t="s">', '<c r="A2" s="1" t="s">')
    .replace('</row><row r="35"', '<c r="F3"><f>B2</f><v>12</v></c></row>'
      + '<row r="4"><c r="B4"><f>SUM(B2:B3)</f><v>20</v></c></row><row r="35"'));
  update("xl/worksheets/sheet2.xml", (xml) => xml.replace("</row></sheetData>",
    '<c r="D2"><f>Totals!$B$2</f><v>12</v></c></row></sheetData>'));
  update("xl/worksheets/sheet3.xml", (xml) => xml.replace("</row></sheetData>",
    '<c r="K1"><f>Totals!B3</f><v>8</v></c></row></sheetData>'));
  update("xl/tables/table1.xml", (xml) => xml
    .replace('ref="A1:C3" totalsRowShown="0"', 'ref="A1:C4" totalsRowCount="1" totalsRowShown="1"')
    .replace('id="2" name="Q4"/>', 'id="2" name="Q4" totalsRowFunction="sum"/>'));
  const book = new WorkbookSession(zipSync(parts));
  try {
    expect(book.sortOptions({ ...sort, revision: 0 }).columns[1]).toMatchObject({ name: "Q4", index: 1 });
    book.sortRows({ ...sort, revision: 0 });
    expect(cell(book, 1, 0).value).toBe("Monitor");
    expect(cell(book, 1, 2)).toMatchObject({ input: "=B2*2", value: "16" });
    expect(cell(book, 2, 0).value).toBe("Keyboard");
    expect(cell(book, 2, 5).input).toBe("=B3");
    expect(cell(book, 3, 1)).toMatchObject({ input: "=SUM(B2:B3)", value: "20", tableMetadata: true });
    expect(cell(book, 1, 3, "sheet:1")).toMatchObject({ input: "=Totals!$B$3", value: "12" });
    const sortedParts = unzipSync(book.save({ revision: 1 }));
    expect(strFromU8(sortedParts["xl/worksheets/sheet1.xml"])).toContain('<c r="A3" s="1" t="s">');
    expect(strFromU8(sortedParts["xl/worksheets/sheet3.xml"])).toContain("<f>Totals!B2</f>");
    expect(strFromU8(sortedParts["xl/tables/table1.xml"]))
      .toContain('<sortState ref="A2:C3"><sortCondition ref="B2:B3"/></sortState>');

    book.apply({ revision: 1, sheetId: sort.sheetId, start: target, inputs: [["15"]] });
    expect(cell(book, 1, 2).value).toBe("30");
    book.move({ revision: 2, direction: "undo" });
    book.move({ revision: 3, direction: "undo" });
    expect(cell(book, 1, 0).value).toBe("Keyboard");
    book.move({ revision: 4, direction: "redo" });
    expect(cell(book, 1, 0).value).toBe("Monitor");
    book.move({ revision: 5, direction: "redo" });
    expect(cell(book, 1, 2).value).toBe("30");
  } finally { book.dispose(); }
});

it("sorts worksheet regions in either direction and leaves unrelated filters untouched", () => {
  const book = new WorkbookSession(fixture);
  const start = { row: 0, column: 4 };
  const end = { row: 2, column: 5 };
  try {
    book.apply({ revision: 0, sheetId: "sheet:1", start, inputs: [["Region", "Total"], ["West", "13"], ["East", "-2"]] });
    const request = { sheetId: "sheet:1", start, end, cursor: start, keyColumn: 5 };
    book.sortRows({ ...request, revision: 1, direction: "ascending" });
    expect(cell(book, 1, 4, "sheet:1").value).toBe("East");
    book.sortRows({ ...request, revision: 2, direction: "descending" });
    expect(cell(book, 1, 4, "sheet:1").value).toBe("West");
    const result = unzipSync(book.save({ revision: 3 }));
    expect(strFromU8(result["xl/worksheets/sheet2.xml"])).toContain('sortCondition ref="F2:F3" descending="1"');
    expect(result["xl/tables/table1.xml"]).toEqual(unzipSync(fixture)["xl/tables/table1.xml"]);
  } finally { book.dispose(); }
});

it("preserves formula strings and structured references, and rejects references that would become discontiguous", () => {
  const permutation = { start: { row: 1, column: 0 }, end: { row: 3, column: 2 },
    rows: new Map([[1, 3], [2, 1], [3, 2]]) };
  expect(sortedFormula('SUM(B2:B4)+LOG10(B2)+Table[B2]+LEN("B2")', "Totals", "Totals", permutation))
    .toBe('SUM(B2:B4)+LOG10(B4)+Table[B2]+LEN("B2")');
  expect(sortedFormula("'Quarterly data'!B$2", "Other", "Quarterly data", permutation)).toBe("'Quarterly data'!B$4");
  expect(() => sortedFormula("SUM(B2:B3)", "Totals", "Totals", permutation)).toThrow(/separate rows/);
});
