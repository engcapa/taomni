import { DRAWIO_MAX_BYTES, parseDrawio } from "../../../crates/taomni-plugin-api/frontend/drawio/drawioCodec";
import { readDrawioGraph } from "../../../crates/taomni-plugin-api/frontend/drawio/drawioModel";
import { prepareDrawioModel } from "../../../crates/taomni-plugin-api/frontend/drawio/drawioProjection";

export const graphXml = (node) => new XMLSerializer().serializeToString(node);

function parseXml(xml) {
  if (xml.length > DRAWIO_MAX_BYTES || /<!DOCTYPE|<!ENTITY/i.test(xml)) throw new Error("draw.io XML exceeds its limits.");
  const doc = new DOMParser().parseFromString(xml, "application/xml");
  if (doc.querySelector("parsererror")) throw new Error("Invalid draw.io XML.");
  return doc;
}

export function openDrawio(text) {
  const pages = parseDrawio(text);
  const document = parseXml(text.trim());
  return { document, pages: pages.map((page) => ({ ...page, xml: graphXml(page.model) })) };
}

export function projectDrawioPage(xml) {
  const model = parseXml(xml).documentElement;
  const { model: render, missingImages } = prepareDrawioModel({ model }, true);
  for (const name of ["page", "pageWidth", "pageHeight", "pageScale", "grid", "gridSize"]) {
    const value = model.getAttribute(name);
    if (value !== null && /^\d+(\.\d+)?$/.test(value) && Number(value) <= 100000) render.setAttribute(name, value);
  }
  return { xml: graphXml(render), missingImages };
}

function styleEntries(style) {
  return style.split(/;(?!base64,|charset=utf-8(?:;base64)?,)/i).filter(Boolean);
}

function styleKey(entry) {
  const separator = entry.indexOf("=");
  return separator < 0 ? entry : entry.slice(0, separator);
}

function mergeStyle(original, previous, next) {
  const changes = new Map(styleEntries(next).map((entry) => [styleKey(entry), entry]));
  for (const entry of styleEntries(previous)) {
    const key = styleKey(entry);
    if (changes.get(key) === entry) changes.delete(key);
    else if (!changes.has(key)) changes.set(key, "");
  }
  const output = styleEntries(original).map((entry) => {
    const key = styleKey(entry);
    if (!changes.has(key)) return entry;
    const replacement = changes.get(key);
    changes.delete(key);
    return replacement;
  });
  output.push(...changes.values());
  return (original.startsWith(";") ? ";" : "") + output.filter(Boolean).join(";") + (original.endsWith(";") ? ";" : "");
}

function applyCellChanges(target, previous, next) {
  for (const key of ["parent", "source", "target", "collapsed", "visible"]) {
    const value = next.getAttribute(key);
    if (value === previous.getAttribute(key)) continue;
    if (value === null) target.cell.removeAttribute(key);
    else target.cell.setAttribute(key, value);
  }
  const previousLabel = previous.getAttribute("value") ?? "";
  const nextLabel = next.getAttribute("value") ?? "";
  if (previousLabel !== nextLabel) {
    target.element.setAttribute(target.element === target.cell ? "value" : "label", nextLabel);
  }
  const oldStyle = previous.getAttribute("style") ?? "";
  const newStyle = next.getAttribute("style") ?? "";
  if (oldStyle !== newStyle) {
    const merged = mergeStyle(target.cell.getAttribute("style") ?? "", oldStyle, newStyle);
    if (merged) target.cell.setAttribute("style", merged);
    else target.cell.removeAttribute("style");
  }
  const geometry = (cell) => cell.querySelector(":scope > mxGeometry");
  const oldGeometry = geometry(previous);
  const newGeometry = geometry(next);
  if (Boolean(oldGeometry) !== Boolean(newGeometry) || (oldGeometry && !oldGeometry.isEqualNode(newGeometry))) {
    geometry(target.cell)?.remove();
    if (newGeometry) target.cell.append(target.cell.ownerDocument.importNode(newGeometry, true));
  }
}

/** The frame edits a safe projection. Reconcile its changes into the original
 * cells so custom object properties, rich labels and offline references survive. */
export function mergeDrawioEdit(originalXml, previousXml, nextXml) {
  const doc = parseXml(originalXml);
  const original = readDrawioGraph(doc.documentElement);
  const previous = readDrawioGraph(parseXml(previousXml).documentElement);
  const next = readDrawioGraph(parseXml(nextXml).documentElement);
  if (next.cells.size > 10000 || next.rootId !== original.rootId) throw new Error("Invalid draw.io edit.");
  const root = doc.documentElement.querySelector(":scope > root");
  for (const [id, { element }] of original.cells) {
    if (previous.cells.has(id) && !next.cells.has(id)) element.remove();
  }
  for (const [id, { cell, element }] of next.cells) {
    const target = original.cells.get(id);
    const before = previous.cells.get(id)?.cell;
    if (before && target) applyCellChanges(target, before, cell);
    else if (!before && !target) root.append(doc.importNode(element, true));
    else throw new Error("draw.io edit does not match the active page.");
  }
  return graphXml(doc.documentElement);
}

export function saveDrawio(diagram, edits) {
  const { document: original, pages } = diagram;
  const doc = original.cloneNode(true);
  if (doc.documentElement.tagName === "mxGraphModel") {
    const page = pages[0];
    return encodeDrawio(edits.get(page.id) ?? page.xml);
  }
  doc.documentElement.setAttribute("compressed", "false");
  Array.from(doc.documentElement.children).forEach((child, index) => {
    const page = pages[index];
    const xml = edits.get(page.id) ?? page.xml;
    const model = doc.importNode(parseXml(xml).documentElement, true);
    if (child.tagName === "diagram") child.replaceChildren(model);
    else child.replaceWith(model);
  });
  return encodeDrawio(graphXml(doc));
}

function encodeDrawio(xml) {
  const bytes = new TextEncoder().encode(xml);
  if (bytes.byteLength > DRAWIO_MAX_BYTES) throw new Error("The edited draw.io document exceeds 20 MiB.");
  return bytes;
}

export function drawioObjects(xml) {
  const { cells } = readDrawioGraph(parseXml(xml).documentElement);
  return Array.from(cells, ([id, { element, cell }]) => ({
    id,
    kind: cell.getAttribute("vertex") === "1" ? "shape" : cell.getAttribute("edge") === "1" ? "edge" : null,
    label: (element === cell ? cell.getAttribute("value") : element.getAttribute("label")) || "",
  })).filter(({ kind }) => kind);
}
