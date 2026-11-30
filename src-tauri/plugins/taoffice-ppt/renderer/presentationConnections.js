import { DRAWING_NS } from "./presentationNotesTemplate.js";
import { encoder, parseXml, PRESENTATION_NS } from "./presentationOpc.js";
import { slideShapeFrames, slideShapeTree } from "./presentationTransforms.js";

const slideNamespaces = [...PRESENTATION_NS];
const maxDrawingId = 0xffffffff;
const validId = (id) => /^[1-9]\d*$/u.test(id ?? "") && Number(id) <= maxDrawingId;
const child = (parent, name, ns = parent?.namespaceURI) => Array.from(parent?.children ?? [])
  .find((element) => element.namespaceURI === ns && element.localName === name);

export const slideConnectorKey = (path) => "slide/connectors/" + path;

export function hasRectangleSites(shape, id) {
  if (!validId(id)) return false;
  const properties = child(shape, "spPr");
  return DRAWING_NS.some((ns) => ["rect", "roundRect"].includes(child(properties, "prstGeom", ns)?.getAttribute("prst")));
}

export function readSlideConnectors(parts, path) {
  const root = parseXml(parts[path], "sld", slideNamespaces);
  return Array.from(slideShapeTree(root)?.children ?? []).flatMap((shape) => {
    if (shape.localName !== "cxnSp" || shape.namespaceURI !== root.namespaceURI) return [];
    const endpoints = child(child(shape, "nvCxnSpPr"), "cNvCxnSpPr");
    if (!endpoints) return [];
    const start = DRAWING_NS.map((ns) => child(endpoints, "stCxn", ns)?.getAttribute("id")).find(validId);
    const end = DRAWING_NS.map((ns) => child(endpoints, "endCxn", ns)?.getAttribute("id")).find(validId);
    return start && end ? [{ start, end }] : [];
  });
}

function site({ x, y, width, height }, index) {
  const positions = [[0.5, 0], [0, 0.5], [0.5, 1], [1, 0.5]];
  const [across, down] = positions[index];
  return { idx: index, x: Math.round(x + width * across), y: Math.round(y + height * down) };
}

function facingSites(first, second) {
  const dx = second.x + second.width / 2 - first.x - first.width / 2;
  const dy = second.y + second.height / 2 - first.y - first.height / 2;
  // The rectangle connection sites run from the top counterclockwise.
  const from = Math.abs(dx) >= Math.abs(dy) ? (dx < 0 ? 1 : 3) : (dy < 0 ? 0 : 2);
  return [site(first, from), site(second, (from + 2) % 4)];
}

function element(parent, ns, tag, attrs = {}) {
  const node = parent.ownerDocument.createElementNS(ns, tag);
  for (const [name, value] of Object.entries(attrs)) node.setAttribute(name, String(value));
  return node;
}

function insertConnector(tree, drawing, id, start, end, first, second) {
  const p = (name, attrs) => element(tree, tree.namespaceURI, "p:" + name, attrs);
  const a = (name, attrs) => element(tree, drawing, "a:" + name, attrs);
  const [head, tail] = facingSites(first, second);
  const connector = p("cxnSp");
  const nonVisual = p("nvCxnSpPr");
  const attachments = p("cNvCxnSpPr");
  attachments.append(a("stCxn", { id: start, idx: head.idx }), a("endCxn", { id: end, idx: tail.idx }));
  nonVisual.append(p("cNvPr", { id, name: "Connector " + id }), attachments, p("nvPr"));

  const properties = p("spPr");
  const flip = {};
  if (head.x > tail.x) flip.flipH = 1;
  if (head.y > tail.y) flip.flipV = 1;
  const transform = a("xfrm", flip);
  transform.append(a("off", { x: Math.min(head.x, tail.x), y: Math.min(head.y, tail.y) }),
    a("ext", { cx: Math.abs(tail.x - head.x), cy: Math.abs(tail.y - head.y) }));
  const geometry = a("prstGeom", { prst: "line" });
  geometry.append(a("avLst"));
  const line = a("ln", { w: 19050 });
  const lineFill = a("solidFill");
  lineFill.append(a("schemeClr", { val: "accent1" }));
  line.append(lineFill);
  properties.append(transform, geometry, line);
  connector.append(nonVisual, properties);
  tree.insertBefore(connector, child(tree, "extLst") ?? null);
}

export function patchSlideConnectors(xml, presentation, additions) {
  if (!additions?.length) return xml;
  const root = parseXml(encoder.encode(xml), "sld", slideNamespaces);
  const tree = slideShapeTree(root);
  if (!tree) throw new Error("The selected slide has no shape tree.");
  const used = new Set(Array.from(root.getElementsByTagNameNS(root.namespaceURI, "cNvPr"),
    (node) => Number(node.getAttribute("id"))));
  const endpoints = new Map(slideShapeFrames(root, presentation)
    .filter(({ shape, id }) => hasRectangleSites(shape, id)).map((shape) => [shape.id, shape]));
  let id = 1;
  for (const { start, end } of additions) {
    const first = endpoints.get(start);
    const second = endpoints.get(end);
    if (!first || !second || start === end || first.position.namespaceURI !== second.position.namespaceURI) {
      throw new Error("Choose two different supported shapes on the same slide.");
    }
    while (used.has(id)) id++;
    if (id > maxDrawingId) throw new Error("The slide has no available drawing identifier.");
    insertConnector(tree, first.position.namespaceURI, id, start, end, first.frame, second.frame);
    used.add(id++);
  }
  return new XMLSerializer().serializeToString(root);
}
