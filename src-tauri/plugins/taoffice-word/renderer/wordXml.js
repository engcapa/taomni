import { SaxesParser } from "saxes";
import { distributeText } from "./wordTextChanges.js";

const WORD_NS = new Set([
  "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
  "http://purl.oclc.org/ooxml/wordprocessingml/main",
]);
export const MAX_PARAGRAPH_LENGTH = 4096;

const isWord = (tag, name) => WORD_NS.has(tag?.uri) && tag.local === name;
const TABLE_PATH = ["tbl", "tr", "tc"];
const PARAGRAPH_MARKERS = new Set(["bookmarkStart", "bookmarkEnd", "proofErr", "commentRangeStart", "commentRangeEnd"]);
const WPS = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";
const VML = "urn:schemas-microsoft-com:vml";

function tableDepth(stack) {
  if (!isWord(stack[0], "document") || !isWord(stack[1], "body")) return -1;
  const ancestors = stack.slice(2, -1);
  if (ancestors.length % TABLE_PATH.length !== 0
    || ancestors.some((tag, index) => !isWord(tag, TABLE_PATH[index % TABLE_PATH.length]))) return -1;
  return ancestors.length / TABLE_PATH.length;
}

function boxParagraphDepth(stack) {
  const shape = stack.at(-3);
  if (!isWord(stack.at(-2), "txbxContent")) return -1;
  const supported = (shape?.uri === WPS && shape.local === "txbx") || (shape?.uri === VML && shape.local === "textbox");
  return supported ? 0 : -1;
}

export function editableParagraphs(xml, { insideTextBox = false } = {}) {
  const parser = new SaxesParser({ xmlns: true });
  const stack = [];
  const paragraphs = [];
  let body = false;
  let paragraphIndex = -1;
  let paragraph;
  let span;
  parser.on("doctype", () => { throw new Error("DOCX XML declarations must not contain a document type."); });
  parser.on("opentag", (tag) => {
    const parent = stack.at(-1);
    stack.push(tag);
    if (stack.length > 128) throw new Error("The Word document is nested too deeply.");
    if (isWord(tag, "p")) paragraphIndex++;
    if (stack.length === 2 && isWord(stack[0], "document") && isWord(tag, "body")) body = true;
    if (!paragraph && isWord(tag, "p")) {
      const depth = insideTextBox ? boxParagraphDepth(stack) : tableDepth(stack);
      if (depth >= 0) paragraph = {
        depth: stack.length, index: paragraphIndex, tableDepth: depth,
        start: xml.lastIndexOf("<", parser.position - 1), supported: true, spans: [],
      };
      return;
    }
    if (!paragraph?.supported) return;
    const level = stack.length - paragraph.depth;
    const child = stack[paragraph.depth];
    const inserted = isWord(child, "ins");
    if (level === 1 && (inserted || isWord(child, "del"))) paragraph.revisions = true;
    if (isWord(child, "del")) return;
    const run = inserted ? stack[paragraph.depth + 1] : child;
    const runDepth = inserted ? 2 : 1;
    if (isWord(child, "pPr") || (isWord(run, "r") && isWord(stack[paragraph.depth + runDepth], "rPr"))) return;
    if (inserted && (level === 1 || (level === 2 && isWord(tag, "r")))) return;
    if (level === 1 && (isWord(tag, "r") || (tag.isSelfClosing && WORD_NS.has(tag.uri) && PARAGRAPH_MARKERS.has(tag.local)))) return;
    if (level === 2 && isWord(parent, "r") && isWord(tag, "commentReference") && tag.isSelfClosing) return;
    if (level === runDepth + 1 && isWord(parent, "r") && isWord(tag, "t")) {
      span = {
        depth: stack.length,
        text: "",
        tagStart: xml.lastIndexOf("<", parser.position - 1),
        valueStart: parser.position,
        space: tag.attributes["xml:space"]?.value,
        closeTag: tag.isSelfClosing ? `</${tag.name}>` : "",
      };
      return;
    }
    paragraph.supported = false;
  });
  parser.on("text", (text) => { if (span) span.text += text; });
  const preserveTextMarkup = () => { if (span) paragraph.supported = false; };
  parser.on("cdata", preserveTextMarkup);
  parser.on("comment", preserveTextMarkup);
  parser.on("processinginstruction", preserveTextMarkup);
  parser.on("closetag", (tag) => {
    if (span && stack.length === span.depth && isWord(tag, "t")) {
      paragraph.spans.push({ ...span, valueEnd: span.closeTag ? span.valueStart : xml.lastIndexOf("</", parser.position - 1) });
      span = undefined;
    }
    if (paragraph && stack.length === paragraph.depth) {
      const text = paragraph.spans.map((entry) => entry.text).join("");
      if (paragraph.supported && (paragraph.spans.length || paragraph.revisions) && validWordText(text)) {
        paragraphs.push({
          id: paragraphs.length, index: paragraph.index, tableDepth: paragraph.tableDepth,
          start: paragraph.start, end: parser.position, text, spans: paragraph.spans, revisions: Boolean(paragraph.revisions),
        });
      }
      paragraph = undefined;
    }
    stack.pop();
  });
  parser.write(xml).close();
  if (!body && !insideTextBox) throw new Error("The DOCX package has no Word document body.");
  return paragraphs;
}

function xmlText(value) {
  return value.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
}

export function validWordText(value) {
  return typeof value === "string" && value.length <= MAX_PARAGRAPH_LENGTH
    && !/[\u0000-\u001f\uFFFE\uFFFF\p{Cs}]/u.test(value);
}

export function validWordTextBoundary(text, offset) {
  return Number.isInteger(offset) && offset >= 0 && offset <= text.length
    && !(offset > 0 && /[\uD800-\uDBFF]/u.test(text[offset - 1]) && /[\uDC00-\uDFFF]/u.test(text[offset]));
}

function textTag(xml, span, value) {
  const original = xml.slice(span.tagStart, span.valueStart);
  const startTag = span.closeTag ? original.replace(/\s*\/>$/u, ">") : original;
  if (value === value.trim() || span.space === "preserve") return startTag;
  if (span.space === undefined) return `${startTag.slice(0, -1)} xml:space="preserve">`;
  return startTag.replace(/(\sxml:space\s*=\s*)(["'])[^"']*\2/u, '$1"preserve"');
}

export function patchParagraphs(xml, paragraphs, edits) {
  let cursor = 0;
  const pieces = [];
  for (const paragraph of paragraphs) {
    if (!edits.has(paragraph.id)) continue;
    const value = edits.get(paragraph.id);
    if (paragraph.revisions) throw new Error("Resolve tracked changes before editing this Word paragraph.");
    if (!validWordText(value)) {
      throw new Error("Use one line of text with up to 4096 characters per paragraph.");
    }
    if (value === paragraph.text) continue;
    const replacements = distributeText(paragraph.spans, paragraph.text, value);
    for (const [index, span] of paragraph.spans.entries()) {
      const replacement = replacements[index];
      if (span.text === replacement) continue;
      pieces.push(xml.slice(cursor, span.tagStart), textTag(xml, span, replacement), xmlText(replacement), span.closeTag);
      cursor = span.valueEnd;
    }
  }
  pieces.push(xml.slice(cursor));
  return pieces.join("");
}
