// @vitest-environment node
import { initWasm } from "@betteroffice/xlsx";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { afterEach, beforeAll, beforeEach, expect, it } from "vitest";
import { captureWorkbookBand, pasteWorkbookBand } from "./workbookBandClipboard.js";
import { MAX_BATCH_CELLS, WorkbookSession } from "./workbookSession.js";

const sheetId = "sheet:0";
const require = createRequire(import.meta.url);
let session;
beforeAll(async () => {
  const dist = dirname(require.resolve("@betteroffice/xlsx"));
  await initWasm(readFileSync(join(dist, "generated/xlsx_wasm_lean_bg.wasm")), { png: false });
});
beforeEach(() => {
  session = new WorkbookSession(readFileSync(new URL("../../../../qa-ui-auto-tests/fixtures/taoffice/quarterly.xlsx", import.meta.url)));
});
afterEach(() => session.dispose());

const capture = (kind, first, last = first) => captureWorkbookBand(session,
  { revision: session.revision, sheetId, kind, first, last }, MAX_BATCH_CELLS);
const paste = (copy, row, column, destination = sheetId) => pasteWorkbookBand(session,
  { revision: session.revision, sheetId: destination, start: { row, column }, copy }, MAX_BATCH_CELLS);
const input = (row, column) => session.handle.cell(0, row, column).input;
const edit = (row, column, inputs) => session.apply({ revision: session.revision, sheetId, start: { row, column }, inputs });

it("copies offscreen inputs and a translated formula, then moves their column and dependent formulas like WPS", () => {
  edit(34, 13, [["=LEN(M35)", "", "=LEN(M99)"]]);
  edit(35, 18, [["replace"]]);
  const row = capture("row", 34);
  expect(row.text.split("\t").slice(12)).toEqual(["Beyond L", "8", "", "0"]);
  paste(row, 35, 12);
  expect([input(35, 1), input(35, 12), input(35, 13), input(35, 18)])
    .toEqual(["Next page", "Beyond L", "=LEN(M36)", ""]);
  const column = capture("column", 12);
  const cut = { ...column, cut: true };
  paste(cut, 32, 14);
  expect([input(34, 12), input(35, 12), input(34, 13), input(35, 13), input(35, 14)])
    .toEqual(["", "", "=LEN(O35)", "=LEN(O36)", "Beyond L"]);
  expect([input(34, 15), input(35, 15)]).toEqual(["=LEN(O99)", "=LEN(O100)"]);
  session.move({ revision: session.revision, direction: "undo" });
  expect(input(35, 15)).toBe("=LEN(M100)");
  expect([input(34, 12), input(35, 13), input(35, 14)]).toEqual(["Beyond L", "=LEN(M36)", ""]);
  session.move({ revision: session.revision, direction: "redo" });
  const reopened = new WorkbookSession(session.save({ revision: session.revision }));
  try { expect(reopened.handle.cell(0, 34, 13).input).toBe("=LEN(O35)"); }
  finally { reopened.dispose(); }
});

it("copies the captured values after source edits and refuses a stale cut or a protected destination", () => {
  const row = capture("row", 34);
  edit(34, 12, [["updated"]]);
  expect(() => paste({ ...row, cut: true }, 35, 0)).toThrow(/revision/);
  expect(() => paste(row, 0, 0)).toThrow(/heading/);
  expect(session.revision).toBe(1);
  paste(row, 35, 0, "sheet:1");
  expect(session.handle.cell(1, 35, 12).input).toBe("Beyond L");
  expect(input(34, 12)).toBe("updated");
});
