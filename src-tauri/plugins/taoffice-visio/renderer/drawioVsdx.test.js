import { readFileSync } from "node:fs";
import { unzipSync, strFromU8 } from "fflate";
import { describe, expect, it } from "vitest";
import { encodeDrawio } from "./drawioFormat.js";
import { exportDrawioVsdx } from "./drawioVsdx.js";

const xml = readFileSync("qa-ui-auto-tests/fixtures/taoffice/visio-editable.drawio", "utf8");

function readXml(zip, part) {
  const source = strFromU8(zip[part]);
  const doc = new DOMParser().parseFromString(source, "application/xml");
  expect(doc.querySelector("parsererror")).toBeNull();
  return doc;
}

describe("draw.io output", () => {
  it("leaves compressed and custom draw.io data intact in an unedited copy", () => {
    expect(strFromU8(encodeDrawio(xml))).toBe(xml);
    expect(() => encodeDrawio("<mxfile><diagram>broken</mxfile>")).toThrow();
  });

  it("converts two pages to real editable Visio parts with labels, styles and matching glue IDs", () => {
    const { bytes, adjustments } = exportDrawioVsdx(xml);
    const packageParts = unzipSync(bytes);
    const pageIndex = readXml(packageParts, "visio/pages/pages.xml");
    expect([...pageIndex.querySelectorAll("Page")].map((page) => page.getAttribute("Name")))
      .toEqual(["Routing", "Delivery notes"]);
    const page = readXml(packageParts, "visio/pages/page1.xml");
    const source = page.querySelector('Shape[ID="1"]');
    expect(source.querySelector("Text").textContent).toBe("Routing intake");
    expect(source.querySelector('Cell[N="FillForegnd"]').getAttribute("V")).toBe("#DAE8FC");
    expect([...page.querySelectorAll("Connect")].map((link) => [
      link.getAttribute("FromSheet"), link.getAttribute("FromCell"), link.getAttribute("ToSheet"),
    ])).toEqual([["3", "BeginX", "1"], ["3", "EndX", "2"]]);
    const second = readXml(packageParts, "visio/pages/page2.xml");
    expect(second.querySelector('Shape[Type="Group"] Shape Text').textContent).toBe("Delivery notes");
    expect(adjustments).toContain("effects");
  });
});
