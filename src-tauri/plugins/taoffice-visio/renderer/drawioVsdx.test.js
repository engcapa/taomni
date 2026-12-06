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
    const label = page.querySelector('Shape[ID="4"]');
    expect(label.querySelector("Text").textContent).toBe("Accepted");
    expect(Number(label.querySelector('Cell[N="PinX"]').getAttribute("V"))).toBeCloseTo(270.5 / 96);
    expect(Number(label.querySelector('Cell[N="PinY"]').getAttribute("V"))).toBeCloseTo(370 / 96);
    const second = readXml(packageParts, "visio/pages/page2.xml");
    expect(second.querySelector('Shape[Type="Group"] Shape Text').textContent).toBe("Delivery notes");
    expect(adjustments).toContain("effects");
  });

  it("places a relative label along the travelled distance of a bent connector", () => {
    const model = `<mxGraphModel pageWidth="300" pageHeight="300"><root>
      <mxCell id="0"/><mxCell id="1" parent="0"/>
      <mxCell id="edge" parent="1" edge="1"><mxGeometry relative="1" as="geometry">
        <mxPoint x="10" y="20" as="sourcePoint"/><mxPoint x="130" y="100" as="targetPoint"/>
        <Array as="points"><mxPoint x="10" y="100"/></Array>
      </mxGeometry></mxCell>
      <mxCell id="label" parent="edge" vertex="1" value="After the turn" style="text;">
        <mxGeometry x="0" y="12" width="48" height="16" relative="1" as="geometry">
          <mxPoint x="3" y="5" as="offset"/>
        </mxGeometry>
      </mxCell>
    </root></mxGraphModel>`;
    const { bytes } = exportDrawioVsdx(model);
    const page = readXml(unzipSync(bytes), "visio/pages/page1.xml");
    const label = page.querySelector('Shape[ID="2"]');
    expect(Number(label.querySelector('Cell[N="PinX"]').getAttribute("V"))).toBeCloseTo(57 / 96);
    expect(Number(label.querySelector('Cell[N="PinY"]').getAttribute("V"))).toBeCloseTo(199 / 96);
  });
});
