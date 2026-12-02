import { SaxesParser } from "saxes";
import { slideParagraphAlignmentKey, validSlideParagraphAlignment } from "./slideParagraphAlignment.js";
import { redistributeText, slideEditText, validStyledRuns } from "./slideTextFormat.js";

export const MAX_SLIDE_TEXT = 4096;
const DRAWING = new Set([
  "http://schemas.openxmlformats.org/drawingml/2006/main",
  "http://purl.oclc.org/ooxml/drawingml/main",
]);
const PRESENTATION = new Set([
  "http://schemas.openxmlformats.org/presentationml/2006/main",
  "http://purl.oclc.org/ooxml/presentationml/main",
]);

function drawing(tag, local) {
  return tag?.local === local && DRAWING.has(tag.uri);
}

function presentation(tag, local) {
  return tag?.local === local && PRESENTATION.has(tag.uri);
}

function supportsTextBody(stack) {
  if (!presentation(stack[0], "sld") || !stack.some((tag) => presentation(tag, "spTree"))) return false;
  const body = stack.at(-2);
  const owner = stack.at(-3);
  return (presentation(body, "txBody") && presentation(owner, "sp"))
    || (drawing(body, "txBody") && drawing(owner, "tc"));
}

export function validSlideText(text) {
  return typeof text === "string" && text.length <= MAX_SLIDE_TEXT
    && !/[\u0000-\u001f\uFFFE\uFFFF\p{Cs}]/u.test(text);
}

export function slideParagraphs(xml) {
  const parser = new SaxesParser({ xmlns: true });
  const stack = [];
  const paragraphs = [];
  const visible = [];
  const shapeIds = new WeakMap();
  let paragraph;
  let span;
  let run;
  let slide = false;
  parser.on("opentag", (tag) => {
    const parent = stack.at(-1);
    stack.push(tag);
    if (stack.length > 128) throw new Error("A presentation slide is nested too deeply.");
    if (stack.length === 1) slide = presentation(tag, "sld");
    if (presentation(tag, "cNvPr") && presentation(parent, "nvSpPr") && presentation(stack.at(-3), "sp")) {
      shapeIds.set(stack.at(-3), tag.attributes.id?.value);
    }

    if (!paragraph && drawing(tag, "p") && supportsTextBody(stack)) {
      paragraph = {
        depth: stack.length, supported: true, spans: [], visualText: "", shapeId: shapeIds.get(stack.at(-3)),
        prefix: tag.prefix, contentStart: parser.position,
      };
      return;
    }
    if (!paragraph) return;
    const depth = stack.length - paragraph.depth;
    const child = stack[paragraph.depth];
    if (depth === 1 && drawing(tag, "r")) {
      run = { start: xml.lastIndexOf("<", parser.position - 1), contentStart: parser.position, prefix: tag.prefix };
    }
    if (depth === 1 && drawing(tag, "pPr")) {
      if (paragraph.properties || paragraph.spans.length) paragraph.supported = false;
      const level = Number(tag.attributes.lvl?.value);
      paragraph.properties = {
        start: xml.lastIndexOf("<", parser.position - 1), end: parser.position,
        alignment: tag.attributes.algn?.value, level: Number.isInteger(level) && level >= 0 && level < 9 ? level : 0,
      };
    }
    if (depth === 2 && drawing(child, "pPr") && drawing(tag, "defRPr")) {
      paragraph.defaults = tag.attributes;
    }
    if (depth === 2 && drawing(child, "r") && drawing(tag, "rPr") && run) {
      if (run.properties || run.text) paragraph.supported = false;
      run.properties = { start: xml.lastIndexOf("<", parser.position - 1), end: parser.position, attributes: tag.attributes };
    }
    if (drawing(child, "pPr") || (drawing(child, "r") && drawing(stack[paragraph.depth + 1], "rPr"))) return;
    if (drawing(child, "endParaRPr") || (depth === 1 && drawing(tag, "r"))) return;
    if (depth === 2 && drawing(tag, "t") && drawing(parent, "r")) {
      if (run.text) paragraph.supported = false;
      run.text = true;
      span = {
        text: "",
        tagStart: xml.lastIndexOf("<", parser.position - 1),
        textStart: parser.position,
        tagName: tag.name,
        empty: tag.isSelfClosing,
        preserveSpace: tag.attributes["xml:space"]?.value === "preserve",
        run,
      };
    } else {
      paragraph.supported = false;
      if (drawing(tag, "br")) paragraph.visualText += "\n";
    }
  });
  parser.on("text", (text) => {
    if (paragraph && drawing(stack.at(-1), "t")) paragraph.visualText += text;
    if (span) span.text += text;
  });
  parser.on("cdata", (text) => {
    if (paragraph && drawing(stack.at(-1), "t")) paragraph.visualText += text;
    if (span) paragraph.supported = false;
  });
  const preventEditing = () => { if (span) paragraph.supported = false; };
  parser.on("comment", preventEditing);
  parser.on("processinginstruction", preventEditing);
  parser.on("doctype", () => { throw new Error("Presentation XML cannot declare a document type."); });
  parser.on("closetag", (tag) => {
    if (span && drawing(tag, "t")) {
      paragraph.spans.push({ ...span, textEnd: span.empty ? span.textStart : xml.lastIndexOf("</", parser.position - 1) });
      span = undefined;
    }
    if (run && drawing(tag, "r") && stack.length === paragraph.depth + 1) {
      run.end = parser.position;
      run = undefined;
    }
    if (paragraph && stack.length === paragraph.depth) {
      const text = paragraph.spans.map((entry) => entry.text).join("");
      if (paragraph.visualText.trim()) visible.push(paragraph.visualText);
      if (paragraph.supported && paragraph.spans.length && validSlideText(text)) {
        const { spans, shapeId, defaults, properties, prefix, contentStart } = paragraph;
        paragraphs.push({ index: paragraphs.length, text, spans, shapeId, defaults, properties, prefix, contentStart });
      }
      paragraph = undefined;
    }
    stack.pop();
  });
  parser.write(xml).close();
  if (!slide) throw new Error("A presentation slide is missing its XML root.");
  return { paragraphs, visible };
}

function escapedText(value) {
  return value.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
}

function textTag(xml, span, text) {
  const original = xml.slice(span.tagStart, span.textStart);
  const tag = span.empty ? original.replace(/\s*\/>$/u, ">") : original;
  if (text.trim() === text || span.preserveSpace) return tag;
  if (/\bxml:space\s*=/u.test(tag)) return tag.replace(/(\sxml:space\s*=\s*)(["'])[^"']*\2/u, '$1"preserve"');
  return tag.slice(0, -1) + ' xml:space="preserve">';
}

function runProperties(xml, run, { bold, italic, underline, strike, fontSizePt }) {
  if (bold === undefined && italic === undefined && underline === undefined
    && strike === undefined && fontSizePt === undefined) {
    return xml.slice(run.start, run.properties?.end ?? run.contentStart);
  }
  const updates = new Map();
  if (bold !== undefined) updates.set("b", Number(bold));
  if (italic !== undefined) updates.set("i", Number(italic));
  if (underline !== undefined) updates.set("u", underline ? "sng" : "none");
  if (strike !== undefined) updates.set("strike", strike ? "sngStrike" : "noStrike");
  if (fontSizePt !== undefined) updates.set("sz", Math.round(fontSizePt * 100));
  if (!run.properties) {
    const name = run.prefix ? run.prefix + ":rPr" : "rPr";
    return xml.slice(run.start, run.contentStart) + "<" + name + attributeText(updates) + "/>";
  }
  const { start, end } = run.properties;
  return xml.slice(run.start, start) + updateTagAttributes(xml.slice(start, end), updates);
}

function updateTagAttributes(tag, updates) {
  // Scan each complete attribute, including quoted values that can contain an equals sign.
  const updated = tag.replace(/(\s+)([^\s=]+)(\s*=\s*)(["'])(.*?)\4/gsu,
    (source, whitespace, name, equals, quote) => {
      if (!updates.has(name)) return source;
      const value = updates.get(name);
      updates.delete(name);
      return whitespace + name + equals + quote + value + quote;
    });
  const endTag = updated.endsWith("/>") ? "/>" : ">";
  return updated.slice(0, -endTag.length) + attributeText(updates) + endTag;
}

function attributeText(attributes) {
  return Array.from(attributes, ([name, value]) => " " + name + '="' + value + '"').join("");
}

function patchStyledRuns(xml, paragraph, pieces, segments, cursor) {
  let next = 0;
  for (const [index, span] of paragraph.spans.entries()) {
    const run = span.run;
    const first = next;
    while (pieces[next]?.span === index) next++;
    const fragments = pieces.slice(first, next);
    if (!fragments.length) fragments.push({ text: "" });
    if (fragments.length === 1 && fragments[0].text === span.text
      && fragments[0].bold === undefined && fragments[0].italic === undefined
      && fragments[0].underline === undefined && fragments[0].strike === undefined
      && fragments[0].fontSizePt === undefined) continue;

    segments.push(xml.slice(cursor, run.start));
    const between = xml.slice(run.properties?.end ?? run.contentStart, span.tagStart);
    const closeTag = span.empty ? "</" + span.tagName + ">" : "";
    const tail = closeTag + xml.slice(span.textEnd, run.end);
    for (const fragment of fragments) {
      const { text } = fragment;
      segments.push(runProperties(xml, run, fragment), between, textTag(xml, span, text), escapedText(text), tail);
    }
    cursor = run.end;
  }
  return cursor;
}

function patchParagraphAlignment(xml, paragraph, alignment, segments, cursor) {
  if (!validSlideParagraphAlignment(alignment)) throw new Error("Invalid PowerPoint paragraph alignment.");
  const { properties, prefix, contentStart } = paragraph;
  if (properties?.alignment === alignment) return cursor;
  const updates = new Map([["algn", alignment]]);
  if (properties) {
    const { start, end } = properties;
    segments.push(xml.slice(cursor, start), updateTagAttributes(xml.slice(start, end), updates));
    return end;
  }
  const name = prefix ? prefix + ":pPr" : "pPr";
  segments.push(xml.slice(cursor, contentStart), "<" + name + attributeText(updates) + "/>");
  return contentStart;
}

export function patchSlideText(xml, paragraphs, edits) {
  const segments = [];
  let cursor = 0;
  for (const paragraph of paragraphs) {
    const alignmentKey = slideParagraphAlignmentKey(paragraph.id);
    if (edits.has(alignmentKey)) cursor = patchParagraphAlignment(xml, paragraph, edits.get(alignmentKey), segments, cursor);
    if (!edits.has(paragraph.id)) continue;
    const value = edits.get(paragraph.id);
    if (Array.isArray(value) && !validStyledRuns(paragraph, value)) throw new Error("Invalid PowerPoint text formatting.");
    if (!validSlideText(Array.isArray(value) ? slideEditText(paragraph, value) : value)) throw new Error("Slide text must be a single line of at most 4096 characters.");
    if (Array.isArray(value)) {
      cursor = patchStyledRuns(xml, paragraph, value, segments, cursor);
      continue;
    }
    if (value === paragraph.text) continue;
    const replacement = redistributeText(paragraph.spans, paragraph.text, value);
    for (const [index, span] of paragraph.spans.entries()) {
      if (replacement[index] === span.text) continue;
      const closeTag = span.empty ? "</" + span.tagName + ">" : "";
      segments.push(xml.slice(cursor, span.tagStart), textTag(xml, span, replacement[index]), escapedText(replacement[index]), closeTag);
      cursor = span.textEnd;
    }
  }
  if (!segments.length) return xml;
  segments.push(xml.slice(cursor));
  return segments.join("");
}
