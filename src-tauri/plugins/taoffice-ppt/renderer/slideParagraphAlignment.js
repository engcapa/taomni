import { currentSlideLayout } from "./presentationLayouts.js";
import {
  checkedRelationships, internalTarget, parseXml, PRESENTATION_NS, relationshipPart, relationships,
} from "./presentationOpc.js";
import { DRAWING_NS } from "./presentationNotesTemplate.js";

const commandAlignments = new Set(["l", "ctr", "r"]);
const cssAlignments = new Map([
  ["l", "left"], ["ctr", "center"], ["r", "right"], ["just", "justify"],
  ["justLow", "justify"], ["dist", "justify"], ["thaiDist", "justify"],
]);

export const slideParagraphAlignmentKey = (id) => id + "#paragraph-align";
export const validSlideParagraphAlignment = (value) => commandAlignments.has(value);
export const paragraphAlignmentCss = (value) => cssAlignments.get(value) ?? "left";

const child = (node, name, drawing = false) => Array.from(node?.children ?? []).find((element) =>
  element.localName === name && (drawing ? DRAWING_NS.includes(element.namespaceURI) : element.namespaceURI === node.namespaceURI));

function listAlignment(list, level) {
  return child(list, "lvl" + (level + 1) + "pPr", true)?.getAttribute("algn")
    ?? child(list, "defPPr", true)?.getAttribute("algn");
}

function shapeAlignment(shape, level) {
  return listAlignment(child(child(shape, "txBody"), "lstStyle", true), level);
}

function placeholder(shape) {
  const properties = child(child(child(shape, "nvSpPr"), "nvPr"), "ph");
  return properties && {
    type: properties.getAttribute("type") || "obj",
    index: properties.getAttribute("idx") || "0",
  };
}

function placeholderShapes(root) {
  const tree = child(child(root, "cSld"), "spTree");
  return Array.from(tree?.children ?? [])
    .filter((element) => element.localName === "sp" && element.namespaceURI === root.namespaceURI)
    .map((shape) => ({ shape, info: placeholder(shape) }))
    .filter(({ info }) => info);
}

function roleOf(type) {
  if (type === "ctrTitle") return "title";
  return type === "obj" ? "body" : type;
}

function masterPart(parts, layout) {
  if (!layout || !parts[relationshipPart(layout)]) return null;
  try {
    const targets = Array.from(checkedRelationships(relationships(parts, relationshipPart(layout))).values())
      .map((link) => internalTarget(layout, link, "slideMaster")).filter(Boolean);
    return targets.length === 1 ? targets[0] : null;
  } catch {
    return null;
  }
}

function optionalPart(parts, path, name) {
  if (!path || !parts[path]) return null;
  try {
    return parseXml(parts[path], name, [...PRESENTATION_NS]);
  } catch {
    return null;
  }
}

export function slideParagraphAlignmentResolver({ parts, file }, slidePath, chosenLayout) {
  const layoutPath = chosenLayout ?? currentSlideLayout(parts, slidePath);
  const layoutShapes = placeholderShapes(optionalPart(parts, layoutPath, "sldLayout"));
  const master = optionalPart(parts, masterPart(parts, layoutPath), "sldMaster");
  const masterShapes = placeholderShapes(master);
  const masterStyles = child(master, "txStyles");
  const defaults = child(optionalPart(parts, file, "presentation"), "defaultTextStyle");

  return (shape, paragraph) => {
    const level = paragraph.properties?.level ?? 0;
    const local = paragraph.properties?.alignment ?? shapeAlignment(shape, level);
    if (local != null) return local;

    const info = placeholder(shape);
    const role = roleOf(info?.type);
    const layoutMatches = info ? layoutShapes.filter(({ info: candidate }) => roleOf(candidate.type) === role) : [];
    const layout = layoutMatches.find(({ info: candidate }) => candidate.index === info?.index)
      ?? (layoutMatches.length === 1 ? layoutMatches[0] : undefined);
    const masterShape = masterShapes.find(({ info: candidate }) => roleOf(candidate.type) === role);
    const style = role === "title" ? "titleStyle" : role === "body" ? "bodyStyle" : "otherStyle";
    return shapeAlignment(layout?.shape, level) ?? shapeAlignment(masterShape?.shape, level)
      ?? listAlignment(child(masterStyles, style), level) ?? listAlignment(defaults, level) ?? "l";
  };
}
