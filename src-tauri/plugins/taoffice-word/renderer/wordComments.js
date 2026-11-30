import { wordFormatting } from "./wordFormatting.js";
import { editableParagraphs, validWordTextBoundary } from "./wordXml.js";
import { setWordReviewAttribute as wordAttribute, wordRangeBoundary, wordReviewElement as wordElement,
  wordRunLength, writeWordReviewText as writeText } from "./wordReviewRange.js";

const REL_NS = "http://schemas.openxmlformats.org/package/2006/relationships";
const TYPES_NS = "http://schemas.openxmlformats.org/package/2006/content-types";
const OFFICE_REL = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const STRICT_REL = "http://purl.oclc.org/ooxml/officeDocument/relationships";
const COMMENTS_TYPE = "application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml";
const REL_PATH = "word/_rels/document.xml.rels";
const TYPES_PATH = "[Content_Types].xml";
const decoder = new TextDecoder("utf-8", { fatal: true });
const serializer = new XMLSerializer();

export const MAX_WORD_COMMENT_LENGTH = 4096;
export const MAX_WORD_COMMENT_AUTHOR_LENGTH = 128;

function openXml(xml, ns, root) {
  if (/<!DOCTYPE/i.test(xml)) throw new Error("Invalid Word review XML.");
  const document = new DOMParser().parseFromString(xml, "application/xml");
  if (document.documentElement?.namespaceURI !== ns || document.documentElement.localName !== root) {
    throw new Error("Invalid Word review XML.");
  }
  return document.documentElement;
}

function targetPart(target) {
  const path = target?.startsWith("/") ? target.slice(1) : `word/${target ?? ""}`;
  if (!/^word\/(?:[\w.-]+\/)*[\w.-]+\.xml$/iu.test(path)
      || path.split("/").some((component) => [".", "..", "__proto__", "constructor", "prototype"].includes(component))) {
    throw new Error("Unsupported Word comment part location.");
  }
  return path;
}

function commentParts(model, parts) {
  const relationships = openXml(parts[REL_PATH] ? decoder.decode(parts[REL_PATH])
    : `<Relationships xmlns="${REL_NS}"/>`, REL_NS, "Relationships");
  const entries = Array.from(relationships.getElementsByTagNameNS(REL_NS, "Relationship"));
  const matches = entries.filter((entry) => [OFFICE_REL, STRICT_REL].some((prefix) =>
    entry.getAttribute("Type") === `${prefix}/comments`));
  if (matches.length > 1 || matches[0]?.getAttribute("TargetMode") === "External") {
    throw new Error("Unsupported Word comments relationship.");
  }
  const relationship = matches[0];
  const path = targetPart(relationship ? relationship.getAttribute("Target") : "comments.xml");
  const content = Object.hasOwn(parts, path) ? parts[path] : undefined;
  if (Boolean(content) !== Boolean(relationship)) throw new Error("The Word comments relationship is incomplete.");
  const comments = openXml(content ? decoder.decode(content) : `<w:comments xmlns:w="${model.ns}"/>`, model.ns, "comments");
  return { relationships, entries, path, comments, create: !relationship };
}

function declareCommentPart(model, parts, review) {
  const types = openXml(decoder.decode(parts[TYPES_PATH]), TYPES_NS, "Types");
  const partName = `/${review.path}`;
  const existing = Array.from(types.getElementsByTagNameNS(TYPES_NS, "Override"))
    .find((entry) => entry.getAttribute("PartName") === partName);
  if (existing && existing.getAttribute("ContentType") !== COMMENTS_TYPE) {
    throw new Error("The Word comments part has a conflicting content type.");
  }
  if (!existing) {
    const entry = types.ownerDocument.createElementNS(TYPES_NS, "Override");
    entry.setAttribute("PartName", partName);
    entry.setAttribute("ContentType", COMMENTS_TYPE);
    types.append(entry);
  }
  const ids = new Set(review.entries.map((entry) => entry.getAttribute("Id")));
  let number = 1;
  while (ids.has(`rId${number}`)) number++;
  const entry = review.relationships.ownerDocument.createElementNS(REL_NS, "Relationship");
  entry.setAttribute("Id", `rId${number}`);
  entry.setAttribute("Type", `${model.ns.startsWith("http://purl.oclc.org/") ? STRICT_REL : OFFICE_REL}/comments`);
  entry.setAttribute("Target", review.path.slice("word/".length));
  review.relationships.append(entry);
  return { [REL_PATH]: serializer.serializeToString(review.relationships), [TYPES_PATH]: serializer.serializeToString(types) };
}

function commentAnchors(model) {
  const anchors = new Map();
  model.nodes.forEach((paragraph, index) => {
    let offset = 0;
    const starts = new Map();
    for (const child of model.children(paragraph)) {
      const id = model.attr(child, "id");
      if (child.localName === "r") offset += wordRunLength(model, child);
      if (child.localName === "ins") {
        for (const run of model.children(child)) offset += wordRunLength(model, run);
      }
      if (child.localName === "commentRangeStart") starts.set(id, offset);
      if (child.localName === "commentRangeEnd" && starts.has(id)) anchors.set(id, { index, start: starts.get(id), end: offset });
    }
  });
  return anchors;
}

export function readWordComments(docx) {
  try {
    const model = wordFormatting(docx.xml);
    const { comments } = commentParts(model, docx.parts);
    const anchors = commentAnchors(model);
    return { available: true, items: model.children(comments).filter((node) => node.localName === "comment").map((comment) => {
      const id = model.attr(comment, "id");
      const paragraphs = Array.from(comment.getElementsByTagNameNS(model.ns, "p"));
      const text = paragraphs.map((paragraph) => Array.from(paragraph.getElementsByTagNameNS(model.ns, "t"))
        .map((slot) => slot.textContent).join("")).join("\n");
      return { id, text, author: model.attr(comment, "author"), anchor: anchors.get(id) };
    }) };
  } catch (error) {
    return { available: false, items: [], error: error.message };
  }
}

export function addWordComment(docx, { index, start, end, selectedText, text, author, date }) {
  const body = docx.xml;
  const paragraph = editableParagraphs(body).find((entry) => entry.index === index);
  if (!paragraph || paragraph.revisions || !validWordTextBoundary(paragraph.text, start) || !validWordTextBoundary(paragraph.text, end)
    || end <= start || paragraph.text.slice(start, end) !== selectedText) return null;
  const normalizedText = text.trim().replace(/\r\n?/g, "\n");
  const normalizedAuthor = author.trim();
  if (!normalizedText || !normalizedAuthor || normalizedText.length > MAX_WORD_COMMENT_LENGTH
    || normalizedAuthor.length > MAX_WORD_COMMENT_AUTHOR_LENGTH
    || /[\u0000-\u0009\u000b-\u001f\uFFFE\uFFFF\p{Cs}]/u.test(normalizedText)
    || /[\u0000-\u001f\uFFFE\uFFFF\p{Cs}]/u.test(normalizedAuthor)) {
    throw new Error("Enter a valid Word comment and author.");
  }
  const model = wordFormatting(body);
  const node = model.nodes[index];
  const review = commentParts(model, docx.parts);
  const used = new Set(model.children(review.comments).map((entry) => model.attr(entry, "id")));
  for (const kind of ["commentRangeStart", "commentRangeEnd", "commentReference"]) {
    for (const marker of model.root.getElementsByTagNameNS(model.ns, kind)) used.add(model.attr(marker, "id"));
  }
  let number = 0;
  while (used.has(String(number))) number++;
  const id = String(number);

  const startMarker = wordElement(model, node.ownerDocument, "commentRangeStart");
  const endMarker = wordElement(model, node.ownerDocument, "commentRangeEnd");
  const run = wordElement(model, node.ownerDocument, "r");
  const reference = wordElement(model, node.ownerDocument, "commentReference");
  for (const marker of [startMarker, endMarker, reference]) wordAttribute(model, marker, "id", id);
  run.append(reference);
  node.insertBefore(endMarker, wordRangeBoundary(model, node, end, "end"));
  endMarker.after(run);
  node.insertBefore(startMarker, wordRangeBoundary(model, node, start, "start"));

  const comment = wordElement(model, review.comments.ownerDocument, "comment");
  wordAttribute(model, comment, "id", id);
  wordAttribute(model, comment, "author", normalizedAuthor);
  wordAttribute(model, comment, "date", date);
  for (const line of normalizedText.split("\n")) {
    const make = (name) => wordElement(model, comment.ownerDocument, name);
    const bodyParagraph = make("p");
    const bodyRun = make("r");
    const slot = make("t");
    writeText(slot, line);
    bodyRun.append(slot);
    bodyParagraph.append(bodyRun);
    comment.append(bodyParagraph);
  }
  review.comments.append(comment);
  const parts = review.create ? declareCommentPart(model, docx.parts, review) : {};
  parts[review.path] = serializer.serializeToString(review.comments);
  return { xml: body.slice(0, paragraph.start) + serializer.serializeToString(node) + body.slice(paragraph.end), parts, id };
}
