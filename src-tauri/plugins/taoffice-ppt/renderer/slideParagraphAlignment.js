import { currentSlideLayout } from "./presentationLayouts.js";
import {
  checkedRelationships, internalTarget, parseXml, PRESENTATION_NS, relationshipPart, relationships,
} from "./presentationOpc.js";
import { DRAWING_NS } from "./presentationNotesTemplate.js";
import { resolveSlideParagraphList } from "./slideParagraphList.js";
import { drawingColorTransform, drawingTextFill, slideColorValue, slideFontSlots } from "./slideTypography.js";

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

function listProperties(list, level) {
  return [child(list, "lvl" + (level + 1) + "pPr", true), child(list, "defPPr", true)].filter(Boolean);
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

function relatedPart(parts, owner, type) {
  if (!owner || !parts[relationshipPart(owner)]) return null;
  try {
    const targets = Array.from(checkedRelationships(relationships(parts, relationshipPart(owner))).values())
      .map((link) => internalTarget(owner, link, type)).filter(Boolean);
    return targets.length === 1 ? targets[0] : null;
  } catch {
    return null;
  }
}

function optionalPart(parts, path, name, namespaces = [...PRESENTATION_NS]) {
  if (!path || !parts[path]) return null;
  try {
    return parseXml(parts[path], name, namespaces);
  } catch {
    return null;
  }
}

function fontsIn(node) {
  return Object.fromEntries(slideFontSlots.map((slot) => [slot, child(node, slot, true)?.getAttribute("typeface")]));
}

function shapeProperties(shape, level, placeholderStyle = false) {
  const body = child(shape, "txBody");
  const paragraph = placeholderStyle && child(child(body, "p", true), "pPr", true);
  return [paragraph, ...listProperties(child(body, "lstStyle", true), level)].filter(Boolean);
}

function inheritedTypography(properties) {
  const fonts = fontsIn(properties);
  const fill = Array.from(properties.children).find((element) => DRAWING_NS.includes(element.namespaceURI)
    && ["solidFill", "noFill", "gradFill", "blipFill", "pattFill", "grpFill"].includes(element.localName));
  if (!fill) return { fonts };
  const color = fill.firstElementChild;
  const attributes = color ? { val: color.getAttribute("val"), lastClr: color.getAttribute("lastClr") } : {};
  const transforms = Array.from(color?.children ?? [])
    .filter((node) => DRAWING_NS.includes(node.namespaceURI))
    .map((node) => drawingColorTransform(node.localName, node.getAttribute("val"))).filter(Boolean);
  return { fonts, fill: drawingTextFill(fill.localName, slideColorValue(color?.localName, attributes), transforms) };
}

function themeFonts(fonts) {
  return { mj: fontsIn(child(fonts, "majorFont", true)), mn: fontsIn(child(fonts, "minorFont", true)) };
}

function themeContext(parts, file, slidePath, root, layoutPath, layout, masterPath, master) {
  const themePath = relatedPart(parts, masterPath ?? file, "theme");
  const theme = optionalPart(parts, themePath, "theme", DRAWING_NS);
  const overridePath = relatedPart(parts, slidePath, "themeOverride") ?? relatedPart(parts, layoutPath, "themeOverride");
  const override = optionalPart(parts, overridePath, "themeOverride", DRAWING_NS);
  const elements = child(theme, "themeElements", true);
  const colors = child(override, "clrScheme", true) ?? child(elements, "clrScheme", true);
  const fontScheme = child(override, "fontScheme", true) ?? child(elements, "fontScheme", true);
  const colorMap = new Map([["tx1", "dk1"], ["tx2", "dk2"], ["bg1", "lt1"], ["bg2", "lt2"]]);
  const masterMapping = child(master, "clrMap");
  const slideMapping = child(root, "clrMapOvr");
  const layoutMapping = child(layout, "clrMapOvr");
  const localMapping = child(slideMapping ?? layoutMapping, "overrideClrMapping", true);
  const mappings = [masterMapping, localMapping];
  for (const mapping of mappings.filter(Boolean)) {
    for (const attribute of mapping.attributes) if (!attribute.namespaceURI) colorMap.set(attribute.localName, attribute.value);
  }
  return {
    fonts: themeFonts(fontScheme),
    colors: new Map(Array.from(colors?.children ?? [], (token) => {
      const color = token.firstElementChild;
      return [token.localName, color && DRAWING_NS.includes(color.namespaceURI) && slideColorValue(color.localName, {
        val: color.getAttribute("val"), lastClr: color.getAttribute("lastClr"),
      })];
    }).filter(([, color]) => typeof color === "string" && color.startsWith("#"))),
    colorMap,
  };
}

export function slideTextStylesResolver({ parts, file }, slidePath, root, chosenLayout) {
  const layoutPath = chosenLayout ?? currentSlideLayout(parts, slidePath);
  const layout = optionalPart(parts, layoutPath, "sldLayout");
  const layoutShapes = placeholderShapes(layout);
  const masterPath = relatedPart(parts, layoutPath, "slideMaster");
  const master = optionalPart(parts, masterPath, "sldMaster");
  const masterShapes = placeholderShapes(master);
  const masterStyles = child(master, "txStyles");
  const defaults = child(optionalPart(parts, file, "presentation"), "defaultTextStyle");
  const theme = themeContext(parts, file, slidePath, root, layoutPath, layout, masterPath, master);

  function ancestors(shape) {
    const info = placeholder(shape);
    const role = roleOf(info?.type);
    const layoutMatches = info ? layoutShapes.filter(({ info: candidate }) => roleOf(candidate.type) === role) : [];
    const layoutShape = layoutMatches.find(({ info: candidate }) => candidate.index === info?.index)
      ?? (layoutMatches.length === 1 ? layoutMatches[0] : undefined);
    const masterShape = info && masterShapes.find(({ info: candidate }) => roleOf(candidate.type) === role);
    return { role, layout: layoutShape?.shape, master: masterShape?.shape };
  }

  function resolve(shape, paragraph, localProperties) {
    const level = paragraph.properties?.level ?? 0;
    const { role, layout, master } = ancestors(shape);
    const style = role === "title" ? "titleStyle" : role === "body" ? "bodyStyle" : "otherStyle";
    const properties = [
      localProperties,
      ...shapeProperties(shape, level),
      ...shapeProperties(layout, level, true),
      ...shapeProperties(master, level, true),
      ...listProperties(child(masterStyles, style), level),
      ...listProperties(defaults, level),
    ].filter(Boolean);
    return {
      alignment: paragraph.properties?.alignment ?? properties.find((node) => node.hasAttribute("algn"))?.getAttribute("algn") ?? "l",
      list: resolveSlideParagraphList(properties, level),
      typography: {
        ...theme,
        properties: properties.filter((node) => node !== localProperties)
          .map((node) => child(node, "defRPr", true)).filter(Boolean).map(inheritedTypography),
      },
    };
  }

  return { resolve, theme, ancestors };
}
