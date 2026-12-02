import { DRAWING_NS } from "./presentationNotesTemplate.js";
import { slideParagraphAlignmentKey, validSlideParagraphAlignment } from "./slideParagraphAlignment.js";
import { isSlideListMarker, slideParagraphListKey, validSlideParagraphListEdit } from "./slideParagraphList.js";
import { attributeText, updateTagAttributes } from "./slideRunXml.js";

export function beginParagraphProperties(xml, tag, end) {
  const level = Number(tag.attributes.lvl?.value);
  return {
    start: xml.lastIndexOf("<", end - 1), openEnd: end,
    prefix: tag.prefix, empty: tag.isSelfClosing, children: [],
    alignment: tag.attributes.algn?.value,
    level: Number.isInteger(level) && level >= 0 && level < 9 ? level : 0,
  };
}

export function openParagraphPropertyChild(xml, tag, end, properties) {
  if (DRAWING_NS.includes(tag.uri)) properties.children.push({ name: tag.local, start: xml.lastIndexOf("<", end - 1) });
}

export function closeParagraphProperties(xml, tag, end, relativeDepth, properties) {
  if (!DRAWING_NS.includes(tag.uri)) return;
  if (relativeDepth === 2) {
    properties.children.at(-1).end = end;
  } else {
    properties.end = end;
    properties.closeStart = properties.empty ? properties.openEnd : xml.lastIndexOf("</", end - 1);
  }
}

function listMarkup(prefix, kind) {
  if (kind === "number") return "<" + prefix + 'buAutoNum type="arabicPeriod"/>';
  if (kind === "bullet") return "<" + prefix + 'buChar char="•"/>';
  return "<" + prefix + "buNone/>";
}

function mergeListMarker(xml, properties, markup) {
  const { openEnd, closeStart, children } = properties;
  const markers = children.filter(({ name }) => isSlideListMarker(name));
  if (!markers.length) {
    const offset = children.find(({ name }) => ["tabLst", "defRPr", "extLst"].includes(name))?.start ?? closeStart;
    return xml.slice(openEnd, offset) + markup + xml.slice(offset, closeStart);
  }
  const [first, ...rest] = markers;
  let markupAndSiblings = xml.slice(openEnd, first.start) + markup;
  let cursor = first.end;
  for (const marker of rest) {
    markupAndSiblings += xml.slice(cursor, marker.start);
    cursor = marker.end;
  }
  return markupAndSiblings + xml.slice(cursor, closeStart);
}

export function patchParagraphProperties(xml, paragraph, edits, segments, cursor) {
  const alignment = edits.get(slideParagraphAlignmentKey(paragraph.id));
  const list = edits.get(slideParagraphListKey(paragraph.id));
  if (alignment !== undefined && !validSlideParagraphAlignment(alignment)) throw new Error("Invalid PowerPoint paragraph alignment.");
  if (list !== undefined && !validSlideParagraphListEdit(list)) throw new Error("Invalid PowerPoint paragraph list.");
  const properties = paragraph.properties;
  const updates = new Map();
  if (alignment !== undefined && alignment !== properties?.alignment) updates.set("algn", alignment);
  if (list) {
    updates.set("marL", list.left);
    updates.set("indent", list.indent);
  }
  if (!updates.size) return cursor;

  const prefix = properties?.prefix ?? paragraph.prefix;
  const qualified = prefix ? prefix + ":" : "";
  const name = qualified + "pPr";
  const start = properties?.start ?? paragraph.contentStart;
  const end = properties?.end ?? paragraph.contentStart;
  const open = properties ? updateTagAttributes(xml.slice(start, properties.openEnd), updates)
    : "<" + name + attributeText(updates) + "/>";
  segments.push(xml.slice(cursor, start));
  if (!list) {
    segments.push(open, properties ? xml.slice(properties.openEnd, end) : "");
  } else {
    segments.push(open.replace(/\s*\/>$/u, ">"));
    const marker = listMarkup(qualified, list.kind);
    segments.push(properties ? mergeListMarker(xml, properties, marker) : marker);
    segments.push(properties && !properties.empty ? xml.slice(properties.closeStart, end) : "</" + name + ">");
  }
  return end;
}
