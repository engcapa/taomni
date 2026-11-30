import { expect, it } from "vitest";
import { inflateSync, strFromU8 } from "fflate";
import { exportVisioDrawio } from "./visioDrawio.js";
import { preparePage } from "./visioSvg.js";

function page(markup, name = "审批 & <review>") {
  return preparePage({ name, svg: `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 60">${markup}</svg>` });
}

function read(pages) {
  const { bytes, adjustments } = exportVisioDrawio(pages);
  const xml = new DOMParser().parseFromString(new TextDecoder().decode(bytes), "application/xml");
  expect(xml.querySelector("parsererror")).toBeNull();
  return { xml, adjustments };
}

const drawing = page(`<g id="LayerVisioid1">
  <path d="M0 0 L40 0 L40 30 L0 30 Z" fill="#dae8fb"/>
  <path d="M0 0 L40 0 L40 30 L0 30 Z" stroke="#123456" fill="none"/>
  <text x="5" y="18"><tspan font-size="12">审批 &amp; &lt;img src=external&gt;</tspan></text>
</g><g id="LayerVisioid2"><path d="M40 15 L55 15 L55 35 L80 35" fill="none" stroke="#123456"/></g>
<g id="LayerVisioid3"><rect x="80" y="20" width="40" height="30" fill="#f2efd7"/></g>`);

it("stores styled shapes and safe text in native cells with exact VSDX endpoints", () => {
  const { xml, adjustments } = read([{ page: drawing, connections: new Map([["2", { start: "1", finish: "3" }]]) }]);
  expect(adjustments).toEqual([]);
  expect(xml.querySelector("diagram").getAttribute("name")).toBe("审批 & <review>");
  expect(xml.querySelector("mxGraphModel").getAttribute("pageWidth")).toBe("160");
  expect(xml.querySelector("mxGraphModel").getAttribute("adaptiveColors")).toBe("none");
  const rectangle = xml.querySelector('mxCell[style*="fillColor=#dae8fb"]');
  expect(rectangle.getAttribute("style")).toContain("strokeColor=#123456");
  const text = xml.querySelector('mxCell[style*="shape=text"]');
  expect(text.getAttribute("parent")).toBe(rectangle.getAttribute("id"));
  expect(text.getAttribute("value")).toContain("审批 &amp; &lt;img src=external&gt;");
  const edge = xml.querySelector("mxCell[edge='1']");
  expect(edge.getAttribute("style")).toContain("rounded=0");
  expect(edge.getAttribute("source")).toBe(rectangle.getAttribute("id"));
  expect(edge.getAttribute("target")).toBe(xml.querySelector('mxCell[style*="fillColor=#f2efd7"]').getAttribute("id"));
  expect(edge.querySelectorAll("Array mxPoint")).toHaveLength(2);
});

it("leaves unglued VSDX terminals free and can infer binary Visio terminals at a unique boundary", () => {
  const { xml } = read([{ page: drawing, connections: new Map() }, { page: drawing }]);
  const [unglued, legacy] = xml.querySelectorAll("mxCell[edge='1']");
  expect(unglued.querySelector("mxPoint[as='sourcePoint']")).toBeTruthy();
  expect(unglued.querySelector("mxPoint[as='targetPoint']")).toBeTruthy();
  expect(legacy.getAttribute("source")).toBeTruthy();
  expect(legacy.getAttribute("target")).toBeTruthy();
  const ambiguous = page(`<rect x="0" y="0" width="40" height="30"/>
    <rect x="0" y="0" width="40" height="30"/><path d="M40 15 L60 15" fill="none" stroke="black"/>`);
  expect(read([{ page: ambiguous }]).xml.querySelector("mxCell[edge='1']").getAttribute("source")).toBeNull();
});

it("recreates nested groups from flattened artwork and reconnects a group with no drawn path", () => {
  const { xml, adjustments } = read([{ page: drawing,
    connections: new Map([["2", { start: "1", finish: "5" }]]),
    parents: new Map([["3", "4"], ["4", "5"]]),
  }]);
  const [outer, inner] = xml.querySelectorAll('mxCell[style*="shape=group"]');
  const target = xml.querySelector('mxCell[style*="fillColor=#f2efd7"]');
  expect(adjustments).toEqual([]);
  expect(inner.getAttribute("parent")).toBe(outer.getAttribute("id"));
  expect(target.getAttribute("parent")).toBe(inner.getAttribute("id"));
  expect(xml.querySelector("mxCell[edge='1']").getAttribute("target")).toBe(outer.getAttribute("id"));
});

it("embeds cubic and elliptical geometry in a portable native stencil", () => {
  const { xml } = read([{ page: page('<path d="M10 10 C30 0 50 10 50 30 A10 7 30 0 1 30 37 Z" fill="#234567"/>') }]);
  const style = xml.querySelector("mxCell[vertex='1']").getAttribute("style");
  const packed = /shape=stencil\(([^)]+)\)/u.exec(style)[1];
  const stencil = decodeURIComponent(strFromU8(inflateSync(Uint8Array.from(atob(packed), (ch) => ch.charCodeAt(0)))));
  const geometry = new DOMParser().parseFromString(stencil, "application/xml");
  expect(geometry.querySelector("curve")).toBeTruthy();
  expect(geometry.querySelector("arc").getAttribute("x-axis-rotation")).toBe("30");
  expect(geometry.querySelector("fill")).toBeTruthy();
});

it("fails an empty export before generating a destination file", () => {
  expect(() => exportVisioDrawio([{ page: page("") }])).toThrow(/No editable drawing objects/u);
});
