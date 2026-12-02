import { DRAWING_NS } from "./presentationNotesTemplate.js";
import {
  drawingColorTransform, drawingTextFill, slideColorValue, slideFontSlots,
} from "./slideTypography.js";

const fillNames = new Set(["noFill", "solidFill", "gradFill", "blipFill", "pattFill", "grpFill"]);
const drawingOrder = [
  "ln", ...fillNames, "effectLst", "effectDag", "highlight", "uLnTx", "uLn", "uFillTx", "uFill",
  ...slideFontSlots, "sym", "hlinkClick", "hlinkMouseOver", "rtl", "extLst",
];

export function xmlAttribute(value) {
  return String(value).replaceAll("&", "&amp;").replaceAll("<", "&lt;")
    .replaceAll('"', "&quot;").replaceAll("'", "&apos;");
}

export function attributeText(attributes) {
  return Array.from(attributes, ([name, value]) => " " + name + '="' + xmlAttribute(value) + '"').join("");
}

export function updateTagAttributes(tag, updates) {
  // Match complete attributes so an equals sign inside an existing value stays data.
  const updated = tag.replace(/(\s+)([^\s=]+)(\s*=\s*)(["'])(.*?)\4/gsu,
    (source, whitespace, name, equals, quote) => {
      if (!updates.has(name)) return source;
      const value = updates.get(name);
      updates.delete(name);
      return whitespace + name + equals + quote + xmlAttribute(value) + quote;
    });
  const endTag = updated.endsWith("/>") ? "/>" : ">";
  return updated.slice(0, -endTag.length) + attributeText(updates) + endTag;
}

export function scanRunProperties(xml, tag, end, depth) {
  return {
    start: xml.lastIndexOf("<", end - 1), openEnd: end, depth,
    prefix: tag.prefix, attributes: tag.attributes, empty: tag.isSelfClosing,
    fonts: {}, children: [],
  };
}

export function openRunPropertyChild(xml, stack, tag, end, properties) {
  const depth = stack.length - properties.depth;
  if (!DRAWING_NS.includes(tag.uri)) return;
  if (depth === 1) {
    properties.children.push({ name: tag.local, start: xml.lastIndexOf("<", end - 1) });
    if (slideFontSlots.includes(tag.local)) properties.fonts[tag.local] = tag.attributes.typeface?.value;
    if (fillNames.has(tag.local)) properties.fill = drawingTextFill(tag.local);
  } else if (depth === 2 && stack.at(-2).local === "solidFill" && DRAWING_NS.includes(stack.at(-2).uri)) {
    const value = slideColorValue(tag.local, { val: tag.attributes.val?.value, lastClr: tag.attributes.lastClr?.value });
    properties.fill = drawingTextFill("solidFill", value);
  } else if (depth === 3 && stack.at(-3).local === "solidFill"
    && DRAWING_NS.includes(stack.at(-3).uri) && DRAWING_NS.includes(stack.at(-2).uri)) {
    const transform = drawingColorTransform(tag.local, tag.attributes.val?.value);
    if (transform) properties.fill?.transforms.push(transform);
  }
}

export function closeRunPropertyChild(xml, tag, end, depth, properties) {
  if (depth === properties.depth) {
    properties.end = end;
    properties.closeStart = properties.empty ? properties.openEnd : xml.lastIndexOf("</", end - 1);
  } else if (depth === properties.depth + 1 && DRAWING_NS.includes(tag.uri)) {
    properties.children.at(-1).end = end;
  }
}

function qualified(prefix, name) {
  return prefix ? prefix + ":" + name : name;
}

function fillMarkup(prefix, value) {
  const tag = qualified(prefix, "solidFill");
  const theme = value.startsWith("scheme:");
  const color = qualified(prefix, theme ? "schemeClr" : "srgbClr");
  return '<' + tag + '><' + color + ' val="' + xmlAttribute(theme ? value.slice(7) : value.slice(1).toUpperCase())
    + '"/></' + tag + '>';
}

function replaceChild(properties, belongs, newName, markup) {
  const old = properties.children.find(({ name }) => belongs(name));
  if (old) return { ...old, markup };
  const rank = drawingOrder.indexOf(newName);
  const next = properties.children.find(({ name }) => drawingOrder.indexOf(name) > rank);
  const position = next?.start ?? properties.closeStart;
  return { start: position, end: position, markup };
}

function typographyPatches(properties, { fontFamily, fontColor }) {
  const { prefix } = properties;
  const patches = [];
  if (fontColor !== undefined) {
    patches.push(replaceChild(properties, (name) => fillNames.has(name), "solidFill", fillMarkup(prefix, fontColor)));
  }
  if (fontFamily !== undefined) {
    for (const slot of slideFontSlots) {
      const markup = '<' + qualified(prefix, slot) + ' typeface="' + xmlAttribute(fontFamily) + '"/>';
      patches.push(replaceChild(properties, (name) => name === slot, slot, markup));
    }
  }
  return patches.sort((a, b) => a.start - b.start || a.end - b.end);
}

function patchRunPropertyChildren(xml, properties, typography) {
  let cursor = properties.openEnd;
  const output = [];
  for (const { start, end, markup } of typographyPatches(properties, typography)) {
    output.push(xml.slice(cursor, start), markup);
    cursor = end;
  }
  output.push(xml.slice(cursor, properties.closeStart));
  return output.join("");
}

export function patchRunProperties(xml, run, { bold, italic, underline, strike, fontSizePt, fontFamily, fontColor }) {
  const updates = new Map();
  if (bold !== undefined) updates.set("b", Number(bold));
  if (italic !== undefined) updates.set("i", Number(italic));
  if (underline !== undefined) updates.set("u", underline ? "sng" : "none");
  if (strike !== undefined) updates.set("strike", strike ? "sngStrike" : "noStrike");
  if (fontSizePt !== undefined) updates.set("sz", Math.round(fontSizePt * 100));
  const typography = fontFamily !== undefined || fontColor !== undefined;
  if (!updates.size && !typography) return xml.slice(run.start, run.properties?.end ?? run.contentStart);

  const properties = run.properties;
  const prefix = properties?.prefix ?? run.prefix;
  const name = qualified(prefix, "rPr");
  const lead = xml.slice(run.start, properties?.start ?? run.contentStart);
  const opening = properties ? updateTagAttributes(xml.slice(properties.start, properties.openEnd), updates)
    : "<" + name + attributeText(updates) + "/>";
  if (!typography) return lead + opening + (properties ? xml.slice(properties.openEnd, properties.end) : "");

  const target = properties ?? { children: [], prefix, openEnd: run.contentStart, closeStart: run.contentStart };
  const children = patchRunPropertyChildren(xml, target, { fontFamily, fontColor });
  const closing = !properties || properties.empty ? "</" + name + ">" : xml.slice(properties.closeStart, properties.end);
  return lead + opening.replace(/\s*\/>$/u, ">") + children + closing;
}
