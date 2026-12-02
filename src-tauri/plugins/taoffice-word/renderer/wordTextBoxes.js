import { twips, TWIPS_PER_INCH, wordFormatting } from "./wordFormatting.js";
import { editableParagraphs } from "./wordXml.js";
import { inheritWordReferences } from "./wordPageDecorations.js";

const WPS = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";
const VML = "urn:schemas-microsoft-com:vml";
const MC = "http://schemas.openxmlformats.org/markup-compatibility/2006";
const WP = [
  "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing",
  "http://purl.oclc.org/ooxml/drawingml/wordprocessingDrawing",
];
const DOC_RELATIONSHIPS = [
  "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
  "http://purl.oclc.org/ooxml/officeDocument/relationships",
];
const RELATIONSHIPS = "http://schemas.openxmlformats.org/package/2006/relationships";
const EMU_PER_INCH = 914400;
const MAX_INCHES = 22;

function ancestor(node, name, namespaces) {
  for (let parent = node.parentElement; parent; parent = parent.parentElement) {
    if (parent.localName === name && namespaces.includes(parent.namespaceURI)) return parent;
  }
  return null;
}

const direct = (node, name, ns) => Array.from(node?.children ?? [])
  .find((element) => element.localName === name && element.namespaceURI === ns);

function emu(value) {
  if (typeof value !== "string" || !/^[+-]?\d+$/u.test(value.trim())) return null;
  const inches = Number(value) / EMU_PER_INCH;
  return Math.abs(inches) <= MAX_INCHES ? inches : null;
}

function offset(relative, value) {
  return value != null && ["page", "margin"].includes(relative) ? { relative, value } : null;
}

function drawingGeometry(box) {
  const shape = ancestor(box, "wsp", [WPS]);
  const anchor = shape && ancestor(shape, "anchor", WP);
  if (!anchor || ["1", "true"].includes(anchor.getAttribute("behindDoc"))) return null;
  const ns = anchor.namespaceURI;
  const extent = direct(anchor, "extent", ns);
  const position = (axis) => {
    const node = direct(anchor, axis, ns);
    return offset(node?.getAttribute("relativeFrom"), emu(direct(node, "posOffset", ns)?.textContent));
  };
  return { width: emu(extent?.getAttribute("cx")), height: emu(extent?.getAttribute("cy")),
    x: position("positionH"), y: position("positionV") };
}

function vmlGeometry(box) {
  const shape = ancestor(box, "shape", [VML]);
  if (!shape) return null;
  const styles = new Map();
  for (const entry of (shape.getAttribute("style") ?? "").split(";")) {
    const colon = entry.indexOf(":");
    if (colon >= 0) styles.set(entry.slice(0, colon).trim().toLowerCase(), entry.slice(colon + 1).trim().toLowerCase());
  }
  if (styles.get("position") !== "absolute" || Number(styles.get("rotation") ?? "0")) return null;
  const maximum = MAX_INCHES * TWIPS_PER_INCH;
  const inches = (value) => {
    const length = twips(value, null, -maximum, maximum);
    return length == null ? null : length / TWIPS_PER_INCH;
  };
  return {
    width: inches(styles.get("width")), height: inches(styles.get("height")),
    x: offset(styles.get("mso-position-horizontal-relative") ?? "margin", inches(styles.get("margin-left") ?? "0")),
    y: offset(styles.get("mso-position-vertical-relative") ?? "margin", inches(styles.get("margin-top") ?? "0")),
  };
}

export function readWordTextBoxes(xml, path) {
  if (!xml.includes("txbxContent")) return [];
  const { root, ns, nodes } = wordFormatting(xml);
  const indices = new Map(nodes.map((node, index) => [node, index]));
  const editable = new Map(editableParagraphs(xml, { insideTextBox: true }).map((paragraph) => [paragraph.index, paragraph]));
  const groups = new Map();
  for (const box of root.getElementsByTagNameNS(ns, "txbxContent")) {
    const shape = box.parentElement;
    const anchor = ancestor(shape, "p", [ns]);
    if (!anchor || ancestor(anchor, "txbxContent", [ns])) continue;
    const alternate = ancestor(box, "AlternateContent", [MC]);
    const key = alternate ?? box;
    if (!groups.has(key)) groups.set(key, []);
    const modern = shape.namespaceURI === WPS;
    const geometry = modern ? drawingGeometry(box) : shape.namespaceURI === VML ? vmlGeometry(box) : null;
    groups.get(key).push({ geometry, modern, anchor: indices.get(anchor),
      blockIndices: Array.from(box.getElementsByTagNameNS(ns, "p"), (node) => indices.get(node)),
      paragraphs: Array.from(box.children, (node) => editable.get(indices.get(node))) });
  }
  return Array.from(groups.values()).flatMap((variants, index) => {
    const box = variants.find(({ modern }) => modern) ?? variants[0];
    const { geometry, paragraphs } = box;
    if (!geometry || !(geometry.width > 0 && geometry.height > 0 && geometry.x && geometry.y)
      || !paragraphs.length || variants.length > 2 || (variants.length === 2 && variants[0].modern === variants[1].modern)
      || !variants.every((variant) => variant.anchor === box.anchor && variant.paragraphs.length === paragraphs.length
        && variant.paragraphs.every((paragraph, offset) => paragraph && paragraph.text === paragraphs[offset]?.text))) return [];
    const id = "box/" + path + "/" + index;
    const assignId = (paragraph, offset) => ({ ...paragraph, id: id + "/" + offset });
    return [{ id, anchor: box.anchor, geometry, paragraphs: paragraphs.map(assignId),
      blockIndices: variants.flatMap(({ blockIndices }) => blockIndices),
      fragments: variants.flatMap(({ paragraphs }) => paragraphs.map(assignId)) }];
  });
}

export function wordHeaderSections(model, parts) {
  const bytes = parts["word/_rels/document.xml.rels"];
  if (!bytes) return { sections: [], alternate: false };
  const decoder = new TextDecoder();
  const parser = new DOMParser();
  const root = parser.parseFromString(decoder.decode(bytes), "application/xml").documentElement;
  if (root.localName !== "Relationships" || root.namespaceURI !== RELATIONSHIPS) {
    return { sections: [], alternate: false };
  }
  const headers = new Map();
  for (const link of root.children) {
    const target = link.getAttribute("Target");
    if (link.namespaceURI !== RELATIONSHIPS || link.localName !== "Relationship"
      || link.getAttribute("TargetMode") === "External" || !DOC_RELATIONSHIPS.some((ns) => link.getAttribute("Type") === ns + "/header")
      || !/^(?:\/word\/)?header[\w.-]*\.xml$/u.test(target ?? "")) continue;
    headers.set(link.getAttribute("Id"), target.startsWith("/") ? target.slice(1) : "word/" + target);
  }
  function enabled(setting) {
    return !!setting && !["0", "false", "off"].includes(model.attr(setting, "val"));
  }
  const settings = parts["word/settings.xml"];
  const settingsRoot = settings && parser.parseFromString(decoder.decode(settings), "application/xml").documentElement;
  const alternate = enabled(model.child(settingsRoot, "evenAndOddHeaders"));
  let inherited = [];
  const sections = model.sections.map((section) => {
    const added = model.children(section).filter((element) => element.localName === "headerReference").map((reference) => {
      const id = DOC_RELATIONSHIPS.map((ns) => reference.getAttributeNS(ns, "id")).find(Boolean);
      return { type: model.attr(reference, "type"), path: headers.get(id) };
    });
    inherited = inheritWordReferences(inherited, added);
    return { references: inherited, titlePage: enabled(model.child(section, "titlePg")) };
  });
  return { sections, alternate };
}

export function wordTextBoxStyle({ x, y, width, height }, paper) {
  const inset = (axis, padding) => axis.relative === "margin" ? `calc(${padding} + ${axis.value}in)` : axis.value + "in";
  return { left: inset(x, paper.paddingLeft), top: inset(y, paper.paddingTop), width: width + "in", height: height + "in" };
}
