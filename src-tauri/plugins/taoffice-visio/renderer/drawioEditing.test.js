import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { graphXml, mergeDrawioEdit, openDrawio, projectDrawioPage, saveDrawio } from "./drawioEditing.js";

const fixture = readFileSync("qa-ui-auto-tests/fixtures/taoffice/visio-editable.drawio", "utf8");
const xml = (value) => new DOMParser().parseFromString(value, "application/xml");
const text = (value) => new TextDecoder().decode(value);

describe("editable draw.io exchange", () => {
  it("reads compressed and expanded pages and preserves untouched graph objects", () => {
    const diagram = openDrawio(fixture);
    const [routing, delivery] = diagram.pages;
    expect(diagram.pages.map((page) => page.name)).toEqual(["Routing", "Delivery notes"]);
    const original = projectDrawioPage(routing.xml).xml;
    const edited = xml(original);
    const intake = edited.querySelector('[id="intake"]');
    intake.setAttribute("value", "Release intake");
    intake.setAttribute("style", intake.getAttribute("style").replace("#dae8fc", "#f8cecc"));
    intake.querySelector("mxGeometry").setAttribute("x", "96");
    const output = mergeDrawioEdit(routing.xml, original, graphXml(edited.documentElement));
    const reopened = openDrawio(text(saveDrawio(diagram, new Map([[routing.id, output]]))));
    const graph = reopened.pages[0].model;
    const object = graph.querySelector('object[id="intake"]');
    expect(object.getAttribute("reference")).toBe("custom-ref");
    expect(object.getAttribute("label")).toBe("Release intake");
    expect(object.querySelector("mxGeometry").getAttribute("x")).toBe("96");
    expect(object.querySelector("mxCell").getAttribute("style")).toContain("fillColor=#f8cecc");
    expect(graph.querySelector('[id="delivery"]').getAttribute("value")).toBe("<b>Delivery</b>");
    expect(graph.querySelector('[id="route"]').getAttribute("source")).toBe("intake");
    expect(reopened.pages[1].model.isEqualNode(delivery.model)).toBe(true);
  });

  it("keeps the original offline image reference when editing unrelated styles", () => {
    const source = fixture.replace("strokeWidth=2;", "strokeWidth=2;image=https://example.invalid/asset.png;");
    const [page] = openDrawio(source).pages;
    const projection = projectDrawioPage(page.xml);
    expect(projection.missingImages).toBe(1);
    expect(projection.xml).not.toContain("example.invalid");
    const after = projection.xml.replace("#dae8fc", "#f8cecc");
    const merged = mergeDrawioEdit(page.xml, projection.xml, after);
    expect(merged).toContain("image=https://example.invalid/asset.png");
    expect(merged).toContain("fillColor=#f8cecc");
  });

  it("rejects malformed drawings without altering the loaded source", () => {
    expect(() => openDrawio("<mxfile><diagram>")).toThrow();
    const [routing] = openDrawio(fixture).pages;
    expect(() => mergeDrawioEdit(routing.xml, routing.xml, "<broken")).toThrow();
  });
});
