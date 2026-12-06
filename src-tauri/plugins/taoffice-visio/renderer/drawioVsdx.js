import { MAX_OFFICE_BYTES } from "../../../crates/taomni-plugin-api/frontend/taofficeLimits.ts";
import { parseDrawio } from "../../../crates/taomni-plugin-api/frontend/drawio/drawioCodec";
import { drawioPlainText } from "../../../crates/taomni-plugin-api/frontend/drawio/drawioProjection";
import { readDrawioGraph } from "../../../crates/taomni-plugin-api/frontend/drawio/drawioModel";
import { cell, writeVsdx, xmlText } from "./vsdxWriter.js";

const PX = 96;
const box = [[0, 0], [1, 0], [1, 1], [0, 1], [0, 0]];
const outlines = {
  rectangle: box,
  text: box,
  label: box,
  swimlane: box,
  rhombus: [[0.5, 0], [1, 0.5], [0.5, 1], [0, 0.5], [0.5, 0]],
  triangle: [[0, 0], [1, 0.5], [0, 1], [0, 0]],
  hexagon: [[0.25, 0], [0.75, 0], [1, 0.5], [0.75, 1], [0.25, 1], [0, 0.5], [0.25, 0]],
  parallelogram: [[0.2, 1], [1, 1], [0.8, 0], [0, 0], [0.2, 1]],
};

function numeric(value, fallback = 0) {
  if (value == null || value === "") return fallback;
  const number = Number(value);
  return Number.isFinite(number) ? Math.max(-1_000_000, Math.min(1_000_000, number)) : fallback;
}

function styleOf(node) {
  const result = Object.create(null);
  const source = node.getAttribute("style") ?? "";
  for (const entry of source.split(/;(?!base64,)/i)) {
    const separator = entry.indexOf("=");
    if (separator > 0) result[entry.slice(0, separator)] = entry.slice(separator + 1);
    else if (entry) result.shape ??= entry;
  }
  return result;
}

function color(value, fallback) {
  return /^#[0-9a-f]{6}$/i.test(value) ? value.toUpperCase() : fallback;
}

function transform(x, y, w, h, angle, style) {
  return cell("PinX", x) + cell("PinY", y) + cell("Width", w) + cell("Height", h)
    + cell("LocPinX", w / 2) + cell("LocPinY", h / 2) + cell("Angle", angle)
    + cell("FlipX", style.flipH === "1" ? 1 : 0) + cell("FlipY", style.flipV === "1" ? 1 : 0);
}

function paint(style, transparent = false) {
  const opacity = Math.max(0, Math.min(100, numeric(style.opacity, 100)));
  return cell("FillForegnd", color(style.fillColor, "#FFFFFF"))
    + cell("FillPattern", transparent || style.fillColor === "none" ? 0 : 1)
    + cell("FillForegndTrans", 1 - numeric(style.fillOpacity, opacity) / 100)
    + cell("LineColor", color(style.strokeColor, "#000000"))
    + cell("LinePattern", transparent || style.strokeColor === "none" ? 0 : style.dashed === "1" ? 2 : 1)
    + cell("LineColorTrans", 1 - numeric(style.strokeOpacity, opacity) / 100)
    + cell("LineWeight", numeric(style.strokeWidth, 1) / PX);
}

function labelXml(node, style) {
  if (!node.label) return "";
  const text = style.html === "1" ? drawioPlainText(node.label) : node.label;
  const flags = numeric(style.fontStyle);
  const align = { left: 0, center: 1, right: 2 }[style.align] ?? 1;
  const char = '<Section N="Character"><Row IX="0">' + cell("Color", color(style.fontColor, "#000000"))
    + cell("Size", numeric(style.fontSize, 12) / PX) + cell("Style", flags & 7) + "</Row></Section>";
  const paragraph = '<Section N="Paragraph"><Row IX="0">' + cell("HorzAlign", align) + "</Row></Section>";
  return char + paragraph + "<Text>" + xmlText(text) + "</Text>";
}

function row(name, index, x, y) {
  return '<Row T="' + name + '" IX="' + index + '">' + cell("X", x) + cell("Y", y) + "</Row>";
}

function geometry(points, noFill = false) {
  return '<Section N="Geometry" IX="0">' + cell("NoFill", noFill ? 1 : 0)
    + points.map(([x, y], i) => row(i ? "LineTo" : "MoveTo", i + 1, x, y)).join("") + "</Section>";
}

function ellipse(w, h) {
  return '<Section N="Geometry" IX="0"><Row T="Ellipse" IX="1">' + cell("X", w / 2) + cell("Y", h / 2)
    + cell("A", w) + cell("B", h / 2) + cell("C", w / 2) + cell("D", h) + "</Row></Section>";
}

function edgeLabelPosition(label, segments, length, start) {
  const offset = point(label.shape?.querySelector(':scope > mxPoint[as="offset"]'));
  const fraction = (Math.max(-1, Math.min(1, label.x)) + 1) / 2;
  const distance = Math.round(fraction * length);
  const segment = segments.find((segment) => distance < segment.end) ?? segments.at(-1);
  if (!segment) return { x: start.x + offset.x, y: start.y + offset.y };
  const { from, dx, dy, size, end } = segment;
  const along = Math.min(1, (distance - (end - size)) / size);
  return {
    x: from.x + dx * along + (dy / size) * label.y + offset.x,
    y: from.y + dy * along - (dx / size) * label.y + offset.y,
  };
}

function convertPage(page, adjustments) {
  const { cells, layerIds } = readDrawioGraph(page.model);
  const layers = new Set(layerIds);
  const nodes = new Map();
  const roots = [];
  const links = [];
  for (const [id, { element, cell: node }] of cells) {
    const edge = node.getAttribute("edge") === "1";
    if (!edge && node.getAttribute("vertex") !== "1") continue;
    const shape = node.querySelector(":scope > mxGeometry");
    const attr = (name, fallback) => numeric(shape?.getAttribute(name), fallback);
    const label = element.getAttribute(element === node ? "value" : "label") ?? "";
    nodes.set(id, {
      id: nodes.size + 1, parent: node.getAttribute("parent"), edge, node, shape, label, style: styleOf(node),
      x: attr("x"), y: attr("y"), width: Math.max(attr("width", 1), 0.01), height: Math.max(attr("height", 1), 0.01),
      relative: shape?.getAttribute("relative") === "1", children: [], edgeLabels: [],
    });
  }
  const pageWidth = Math.max(1, numeric(page.model.getAttribute("pageWidth"), 827));
  const pageHeight = Math.max(1, numeric(page.model.getAttribute("pageHeight"), 1169));
  if (layers.size > 1) adjustments.add("layers");
  for (const node of nodes.values()) {
    const parent = nodes.get(node.parent);
    if (parent?.edge && node.relative && !node.edge) parent.edgeLabels.push(node);
    else if (parent && !parent.edge) parent.children.push(node);
    else roots.push(node);
    if (node.relative && !node.edge && parent && !parent.edge) {
      node.x = parent.width * node.x + point(node.shape?.querySelector('mxPoint[as="offset"]')).x;
      node.y = parent.height * node.y + point(node.shape?.querySelector('mxPoint[as="offset"]')).y;
    }
    if (node.node.getAttribute("visible") === "0" || node.node.getAttribute("collapsed") === "1") adjustments.add("visibility");
  }

  function offset(node) {
    let x = 0;
    let y = 0;
    for (let parent = nodes.get(node?.parent); parent; parent = nodes.get(parent.parent)) {
      x += parent.x;
      y += parent.y;
    }
    return { x, y };
  }

  function connector(node, boundsHeight) {
    // Convert both endpoints into the connector's parent coordinates.
    const origin = offset(node);
    function endpoint(attribute, name) {
      const target = nodes.get(node.node.getAttribute(attribute));
      if (!target || target.edge) return { ...point(node.shape?.querySelector('mxPoint[as="' + name + '"]')), target: null };
      const center = offset(target);
      const prefix = attribute === "source" ? "exit" : "entry";
      return {
        target,
        x: center.x + target.x + numeric(node.style[prefix + "X"], 0.5) * target.width - origin.x,
        y: center.y + target.y + numeric(node.style[prefix + "Y"], 0.5) * target.height - origin.y,
      };
    }
    const begin = endpoint("source", "sourcePoint");
    const end = endpoint("target", "targetPoint");
    const ax = begin.x / PX;
    const ay = (boundsHeight - begin.y) / PX;
    const bx = end.x / PX;
    const by = (boundsHeight - end.y) / PX;
    const distance = Math.max(0.001, Math.hypot(bx - ax, by - ay));
    const angle = Math.atan2(by - ay, bx - ax);
    const steps = [...(node.shape?.querySelectorAll(':scope > Array[as="points"] > mxPoint') ?? [])].map(point);
    const points = [[0, 0], ...steps.map((p) => {
      const x = p.x / PX - ax;
      const y = (boundsHeight - p.y) / PX - ay;
      return [x * Math.cos(angle) + y * Math.sin(angle), -x * Math.sin(angle) + y * Math.cos(angle)];
    }), [distance, 0]];
    const xy = (prefix, x, y, target) => {
      if (target) links.push('<Connect FromSheet="' + node.id + '" FromCell="' + prefix + 'X" FromPart="'
        + (prefix === "Begin" ? 9 : 12) + '" ToSheet="' + target.id + '" ToCell="PinX" ToPart="3"/>');
      return cell(prefix + "X", x) + cell(prefix + "Y", y);
    };
    if (node.style.curved === "1" || node.style.edgeStyle && !steps.length) adjustments.add("routes");
    const arrow = (value) => (value && value !== "none") ? 4 : 0;
    const shape = '<Shape ID="' + node.id + '" Type="Shape">'
      + transform((ax + bx) / 2, (ay + by) / 2, distance, 0, angle, node.style)
      + cell("OneD", 1) + xy("Begin", ax, ay, begin.target) + xy("End", bx, by, end.target)
      + cell("BeginArrow", arrow(node.style.startArrow)) + cell("EndArrow", arrow(node.style.endArrow ?? "classic"))
      + paint(node.style) + labelXml(node, node.style) + geometry(points, true) + "</Shape>";
    if (node.edgeLabels.length === 0) return shape;
    const route = [begin, ...steps, end];
    const segments = [];
    let length = 0;
    for (let index = 1; index < route.length; index++) {
      const from = route[index - 1];
      const dx = route[index].x - from.x;
      const dy = route[index].y - from.y;
      const size = Math.hypot(dx, dy);
      if (size === 0) continue;
      length += size;
      segments.push({ from, dx, dy, size, end: length });
    }
    return shape + node.edgeLabels.map((label) => render({
      ...label, ...edgeLabelPosition(label, segments, length, begin),
    }, boundsHeight)).join("");
  }

  function render(node, boundsHeight) {
    if (node.edge) return connector(node, boundsHeight);
    const { style } = node;
    const shape = style.shape ?? "rectangle";
    const w = node.width / PX;
    const h = node.height / PX;
    const group = node.children.length > 0 && shape === "group";
    const text = ["text", "label"].includes(shape) && !style.fillColor && !style.strokeColor;
    if (!Object.hasOwn(outlines, shape) && shape !== "ellipse" && !group) adjustments.add("shapes");
    if (style.gradientColor || style.image || style.shadow === "1" || /<[^>]+>/u.test(node.label)) adjustments.add("effects");
    const outline = Object.hasOwn(outlines, shape) ? outlines[shape] : box;
    const path = shape === "ellipse" ? ellipse(w, h) : geometry(outline.map(([x, y]) => [x * w, y * h]));
    const children = node.children.length ? "<Shapes>" + node.children.map((child) => render(child, node.height)).join("") + "</Shapes>" : "";
    return '<Shape ID="' + node.id + '" Type="' + (children ? "Group" : "Shape") + '">'
      + transform(node.x / PX + w / 2, (boundsHeight - node.y) / PX - h / 2, w, h, -numeric(style.rotation) * Math.PI / 180, style)
      + paint(style, text || group) + (style.rounded === "1" ? cell("Rounding", Math.min(w, h) / 8) : "")
      + labelXml(node, style) + (group ? "" : path) + children + "</Shape>";
  }

  return {
    name: page.name, width: pageWidth / PX, height: pageHeight / PX,
    shapes: roots.map((node) => render(node, pageHeight)).join(""), connects: links.join(""),
  };
}

function point(element) {
  return { x: numeric(element?.getAttribute("x")), y: numeric(element?.getAttribute("y")) };
}

export function exportDrawioVsdx(xml) {
  const adjustments = new Set();
  const pages = parseDrawio(xml, MAX_OFFICE_BYTES).map((page) => convertPage(page, adjustments));
  return { bytes: writeVsdx(pages), adjustments: [...adjustments].sort() };
}
