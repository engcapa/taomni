import { strFromU8, unzipSync } from "fflate";
import { expect, it } from "vitest";
import { createDocument } from "./createDocument.js";

it("links a usable default cell style for a new blank workbook", () => {
  const parts = unzipSync(createDocument("xlsx"));
  const xml = (path) => new DOMParser().parseFromString(strFromU8(parts[path]), "application/xml");
  const relation = xml("xl/_rels/workbook.xml.rels").querySelector('Relationship[Type$="/styles"]');
  const path = "xl/" + relation.getAttribute("Target");
  const type = xml("[Content_Types].xml").querySelector(`Override[PartName="/${path}"]`);
  expect(type.getAttribute("ContentType")).toContain("spreadsheetml.styles+xml");
  const styles = xml(path);
  expect(styles.querySelector('cellStyle[name="Normal"]').getAttribute("xfId")).toBe("0");
  for (const group of ["cellXfs", "cellStyleXfs"]) {
    const xf = styles.querySelector(group + " > xf");
    for (const key of ["font", "fill", "border"]) {
      expect(xf.getAttribute(key + "Id")).toBe("0");
      expect(styles.querySelector(key + "s > " + key)).not.toBeNull();
    }
  }
  expect(xml("xl/worksheets/sheet1.xml").querySelector("sheetData").childElementCount).toBe(0);
});
