// @vitest-environment node
import { readFileSync } from "node:fs";
import { expect, it } from "vitest";
import { strToU8, zipSync } from "fflate";
import { workbookNeedsCopy } from "./workbookSavePolicy.js";

it.each([
  "docMetadata/LabelInfo.xml",
  "xl/media/logo.svg",
  "xl/tables/table1.xml",
  "xl/pivotTables/pivotTable1.xml",
  "_xmlsignatures/sig1.xml",
  "xl/vbaProjectSignatureAgile.bin",
])(
  "protects the source workbook with %s",
  (name) => expect(workbookNeedsCopy(zipSync({ [name]: strToU8("fixture") }))).toBe(true),
);

it("protects SalesTemplate and recognizes a workbook eligible for original save", () => {
  const read = (name) => readFileSync(new URL(`../../../../qa-ui-auto-tests/fixtures/taoffice/${name}`, import.meta.url));
  expect(workbookNeedsCopy(read("SalesTemplate.xlsx"))).toBe(true);
  expect(workbookNeedsCopy(read("macro-workbook.xlsm"))).toBe(true);
  expect(workbookNeedsCopy(read("sales-analysis.xlsx"))).toBe(false);
  expect(workbookNeedsCopy(strToU8("uninspectable"))).toBe(true);
});
