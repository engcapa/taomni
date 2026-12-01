import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { strFromU8, strToU8, unzipSync, zipSync } from "fflate";
import { exportProjectWorkbook } from "./projectWorkbook.js";
import { importProjectWorkbook } from "./readProjectWorkbook.js";
import { parseProject } from "./projectXml.js";
import { workbookDate } from "./projectWorkbookCalendar.js";

const fixture = (name) => readFileSync(resolve("qa-ui-auto-tests/fixtures/taoffice", name));
const original = parseProject(fixture("shift-plan.mppx"));
const calendars = (source) => source.match(/<Calendars>[\s\S]+?<\/Calendars>/u)[0];

function editCells(bytes, sheet, edits) {
  const path = `xl/worksheets/sheet${sheet}.xml`;
  const files = unzipSync(bytes);
  let xml = strFromU8(files[path]);
  for (const [address, value] of Object.entries(edits)) {
    const cell = new RegExp(String.raw`<c r="${address}"(?=[ />])[^>]*?(?:/>|>[\s\S]*?</c>)`, "u");
    if (!cell.test(xml)) throw new Error(`Missing cell ${address}`);
    const data = typeof value === "number" ? `<v>${value}</v>` : `<is><t>${value}</t></is>`;
    xml = xml.replace(cell, `<c r="${address}"${typeof value === "string" ? ' t="inlineStr"' : ""}>${data}</c>`);
  }
  files[path] = strToU8(xml);
  return zipSync(files);
}

describe("Project Excel interchange", () => {
  it("exports an auto-calculating workbook and reloads its original project byte for byte", () => {
    const workbook = exportProjectWorkbook(original);
    const files = unzipSync(workbook);
    expect(strFromU8(files["xl/workbook.xml"])).toContain('calcMode="auto" fullCalcOnLoad="1"');
    expect(strFromU8(files["xl/worksheets/sheet2.xml"])).toContain('conditionalFormatting sqref="D3:CI5"');
    const schedule = strFromU8(files["xl/worksheets/sheet7.xml"]);
    expect(schedule).toContain("_xlfn.LET");
    expect(schedule).toContain('<f t="shared" si="0" ref="F2:H2">');
    expect(schedule).toContain('<f t="shared" si="0"/>');
    expect(importProjectWorkbook(workbook).xml).toEqual(original.xml);
  });

  it("reads a recalculated workbook saved by another spreadsheet application", () => {
    const project = importProjectWorkbook(fixture("project-edited.xlsx"));
    expect(project.tasks.map(({ start, finish }) => [start, finish])).toEqual([
      ["2026-12-01T08:00:00", "2026-12-03T17:00:00"],
      ["2026-12-04T10:00:00", "2026-12-04T15:00:00"],
      ["2026-12-01T08:00:00", "2026-12-01T10:00:00"],
    ]);
    expect(project.xml).toContain("<LinkLag>1200</LinkLag>");
    expect(calendars(project.xml)).toEqual(calendars(original.xml));
    expect(project.xml).toContain("<Baseline><Number>0</Number>");
  });

  it("recomputes a changed dependency to a later workbook row with both dates entered", () => {
    const serial = (day) => workbookDate(Date.UTC(2026, 11, day));
    const tasks = editCells(exportProjectWorkbook(original), 1, { B4: "Publish release notes", D4: serial(4), E4: serial(4) });
    const edited = editCells(tasks, 3, { B4: 3 });
    const project = importProjectWorkbook(edited);
    expect(project.tasks[1]).toMatchObject({ predecessors: ["3"], start: "2026-12-07T08:00:00", finish: "2026-12-07T12:00:00" });
    expect(project.tasks[2]).toMatchObject({ name: "Publish release notes", start: "2026-12-04T08:00:00", finish: "2026-12-04T17:00:00" });
    expect(calendars(project.xml)).toEqual(calendars(original.xml));
  });

  it("rejects a dependency cycle and a different workbook layout", () => {
    const cycle = editCells(exportProjectWorkbook(original), 3, { B2: 2 });
    expect(() => importProjectWorkbook(cycle)).toThrow("contain a cycle");
    expect(() => importProjectWorkbook(fixture("quarterly.xlsx"))).toThrow("exported from TaOffice Project");
  });
});
