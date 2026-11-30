// @vitest-environment node
import { initWasm } from "@betteroffice/xlsx";
import { strFromU8, unzipSync } from "fflate";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { afterEach, beforeAll, beforeEach, expect, it } from "vitest";
import { WorkbookSession } from "./workbookSession.js";

const require = createRequire(import.meta.url);
const fixture = new URL("../../../../qa-ui-auto-tests/fixtures/taoffice/quarterly.xlsx", import.meta.url);
const original = readFileSync(fixture);
const sheetId = "sheet:0";
const range = { sheetId, start: { row: 0, column: 0 }, end: { row: 2, column: 1 } };
let session;

beforeAll(async () => {
  const engine = dirname(require.resolve("@betteroffice/xlsx"));
  await initWasm(readFileSync(join(engine, "generated", "xlsx_wasm_lean_bg.wasm")), { png: false });
});
beforeEach(() => { session = new WorkbookSession(original); });
afterEach(() => session.dispose());

const view = (book) => book.view({ sheetId, row: 0, column: 0 }).charts;

it("inserts a live column chart as a single undo step and updates its exported cache", () => {
  expect(session.insertColumnChart({ ...range, revision: 0 })).toMatchObject({ revision: 1, canUndo: true });
  expect(view(session)).toMatchObject([{ categories: ["Keyboard", "Monitor"],
    series: [{ title: "Q4", values: [12, 8] }],
  }]);
  expect(session.move({ revision: 1, direction: "undo" }).identity).toBe(0);
  expect(view(session)).toEqual([]);
  session.move({ revision: 2, direction: "redo" });
  session.apply({ revision: 3, sheetId, start: { row: 1, column: 1 }, inputs: [["-21"]] });
  expect(view(session)[0].series[0].values).toEqual([-21, 8]);

  const saved = session.save({ revision: 4 });
  const parts = unzipSync(saved);
  expect(strFromU8(parts["xl/charts/chart1.xml"])).toContain("<c:v>-21</c:v>");
  expect(strFromU8(parts["xl/worksheets/sheet1.xml"])).toMatch(/<drawing .+r:id="rId2"\/>[\s\S]*<tableParts/u);
  expect(parts["xl/tables/table1.xml"]).toEqual(unzipSync(original)["xl/tables/table1.xml"]);
  const reopened = new WorkbookSession(saved);
  try {
    expect(view(reopened)).toMatchObject([{ categories: ["Keyboard", "Monitor"],
      series: [{ title: "Q4", values: [-21, 8] }],
    }]);
    reopened.insertColumnChart({ ...range, revision: 0 });
    const withSecondChart = unzipSync(reopened.save({ revision: 1 }));
    expect(withSecondChart["xl/charts/chart1.xml"]).toEqual(parts["xl/charts/chart1.xml"]);
    expect(withSecondChart["xl/charts/chart2.xml"]).toBeDefined();
    expect(strFromU8(withSecondChart["xl/drawings/drawing1.xml"]).match(/<xdr:twoCellAnchor /gu)).toHaveLength(2);
  } finally { reopened.dispose(); }
});

it("rejects a nonnumeric source without changing workbook history or parts", () => {
  session.apply({ revision: 0, sheetId, start: { row: 1, column: 1 }, inputs: [["pending"], ["expired"]] });
  const before = session.save({ revision: 1 });
  expect(() => session.insertColumnChart({ ...range, revision: 1 })).toThrow(/Each series needs at least one number/);
  expect(session.state()).toMatchObject({ revision: 1, identity: 1 });
  expect(view(session)).toEqual([]);
  expect(unzipSync(session.save({ revision: 1 }))).toEqual(unzipSync(before));
});
