import { updateOfficeArchive } from "../../../crates/taomni-plugin-api/frontend/officeSave.js";
import { zipOfficeParts } from "../../../crates/taomni-plugin-api/frontend/officeArchive.js";
import { MAX_OFFICE_BYTES } from "../../../crates/taomni-plugin-api/frontend/taofficeLimits.ts";
import { deflateSync, inflateSync, unzipSync, zipSync } from "fflate";
import { wordMeasurementParts } from "./wordMeasurementParts.js";
import { editableParagraphs, patchParagraphs } from "./wordXml.js";
import { patchWordFormatting, wordFormatting } from "./wordFormatting.js";
import { readWordTextBoxes } from "./wordTextBoxes.js";
import { wordSectionDecorations } from "./wordPageDecorations.js";
import { readWordPageFields } from "./wordPageFields.js";
import { changeWordParagraph } from "./wordParagraphStructure.js";
import { patchWordParagraphMarks } from "./wordParagraphMarks.js";
import { mergeWordEngineParagraph, wordEngineOperation } from "./wordEngineValidation.js";
import { addWordComment } from "./wordComments.js";
import { resolveWordRevision, trackWordRevision } from "./wordRevisions.js";

export const MAX_DOCX_BYTES = MAX_OFFICE_BYTES;
const MAX_EXPANDED_BYTES = 64 * 1024 * 1024;
const MAX_XML_BYTES = 8 * 1024 * 1024;
const MAX_PARTS = 2048;
const DOCX_DOCUMENT = "word/document.xml";
export const WORD_BODY_STRUCTURE = "word/body";
export const WORD_REVIEW_PARTS = "word/review-parts";
const decoder = new TextDecoder("utf-8", { fatal: true });
const encoder = new TextEncoder();

export function openDocx(bytes) {
  if (bytes.length > MAX_DOCX_BYTES) throw new Error("DOCX preview is limited to 512 MiB.");
  if (bytes.length < 22) throw new Error("Open a valid Word DOCX package.");
  const names = new Set();
  let expanded = 0;
  const parts = unzipSync(bytes, {
    filter(part) {
      const path = part.name.replace(/\/$/, "");
      if (/[:\\\u0000]/u.test(path) || path.split("/").some((segment) => !segment
        || [".", "..", "__proto__", "constructor", "prototype"].includes(segment))) {
        throw new Error("Invalid path in the DOCX package.");
      }
      if (names.has(path)) throw new Error("Duplicate path in the DOCX package.");
      names.add(path);
      expanded += part.originalSize;
      if (expanded > MAX_EXPANDED_BYTES + bytes.length || names.size > MAX_PARTS
        || (/\.(?:xml|rels)$/iu.test(path) && part.originalSize > MAX_XML_BYTES)
        || (part.compression === 0 && part.size !== part.originalSize)) {
        throw new Error("The unpacked DOCX exceeds the preview limits.");
      }
      return !part.name.endsWith("/");
    },
  });
  if (!parts[DOCX_DOCUMENT] || !parts["[Content_Types].xml"]) {
    throw new Error("Open a valid Word DOCX package.");
  }
  for (const [name, part] of Object.entries(parts)) {
    if (!/\.(?:xml|rels)$/i.test(name)) continue;
    if (part.length > MAX_XML_BYTES || /<!DOCTYPE/i.test(decoder.decode(part))) {
      throw new Error("The DOCX contains an unsupported XML part.");
    }
  }
  const xml = decoder.decode(parts[DOCX_DOCUMENT]);
  const protection = parts["word/settings.xml"] && /<[\w.-]*:?documentProtection\b/.test(decoder.decode(parts["word/settings.xml"]));
  const signed = [...names].some((name) => name.toLowerCase().startsWith("_xmlsignatures/"));
  const macroEnabled = [...names].some((name) => name.toLowerCase() === "word/vbaproject.bin")
    || decoder.decode(parts["[Content_Types].xml"]).includes("application/vnd.ms-word.document.macroEnabled.main+xml");
  return documentWithBody({ bytes, parts, editable: !protection && !signed && !macroEnabled }, xml);
}

function documentWithBody(docx, xml) {
  const { parts, editable } = docx;
  const paragraphs = editableParagraphs(xml);
  const model = wordFormatting(xml);
  const decorations = wordSectionDecorations(model, parts);
  const textBoxes = new Map();
  if (editable) {
    textBoxes.set(DOCX_DOCUMENT, readWordTextBoxes(xml, DOCX_DOCUMENT));
    const paths = new Set(decorations.sections.flatMap(({ headerRefs, titlePage }) => headerRefs
      .filter(({ type }) => type === "default" || type === "even" && decorations.alternate || type === "first" && titlePage)
      .map(({ path }) => path)));
    for (const path of paths) {
      if (!path || !parts[path]) continue;
      textBoxes.set(path, readWordTextBoxes(decoder.decode(parts[path]), path));
    }
  }
  return { ...docx, xml, paragraphs: editable ? paragraphs : [], textBoxes, decorations,
    pageFields: editable ? readWordPageFields(parts, model) : new Map() };
}

function reviewParts(value) {
  if (!value) return {};
  const entries = Object.entries(JSON.parse(decoder.decode(inflateSync(value))));
  if (entries.length > 3) throw new Error("Invalid Word review parts.");
  return Object.fromEntries(entries.map(([path, xml]) => {
    if (path !== "[Content_Types].xml" && path !== "word/_rels/document.xml.rels"
      && (!/^word\/(?:[\w.-]+\/)*[\w.-]+\.xml$/iu.test(path) || path === DOCX_DOCUMENT
        || path.split("/").some((part) => [".", "..", "constructor", "prototype", "__proto__"].includes(part)))) {
      throw new Error("Invalid Word review part path.");
    }
    if (typeof xml !== "string" || /<!DOCTYPE/i.test(xml)) throw new Error("Invalid Word review XML.");
    const bytes = encoder.encode(xml);
    if (bytes.length > MAX_XML_BYTES) throw new Error("The edited Word review part exceeds the supported size.");
    return [path, bytes];
  }));
}

export function wordDocumentForStructure(docx, structure, review) {
  if (!structure && !review) return docx;
  const parts = review ? { ...docx.parts, ...reviewParts(review) } : docx.parts;
  const xml = structure ? decoder.decode(inflateSync(structure)) : docx.xml;
  return documentWithBody({ ...docx, parts }, xml);
}

function updatedPart(original, body, targets, docx, edits) {
  targets.sort((a, b) => a.start - b.start);
  const text = patchParagraphs(original, targets, edits);
  return body ? patchWordFormatting(text, edits, docx.paragraphs) : text;
}

function editedParts(originalDocx, edits) {
  if (!edits.size) return originalDocx.parts;
  if (!originalDocx.editable) throw new Error("The DOCX is protected.");
  const docx = wordDocumentForStructure(originalDocx, edits.get(WORD_BODY_STRUCTURE), edits.get(WORD_REVIEW_PARTS));
  const updates = {};
  for (const [path, boxes] of docx.textBoxes) {
    const body = path === DOCX_DOCUMENT;
    const original = body ? docx.xml : decoder.decode(docx.parts[path]);
    const targets = boxes.flatMap(({ fragments }) => fragments);
    if (body) targets.push(...docx.paragraphs);
    const xml = updatedPart(original, body, targets, docx, edits);
    if (xml !== (body ? originalDocx.xml : original)) updates[path] = encoder.encode(xml);
  }
  return Object.keys(updates).length ? { ...docx.parts, ...updates } : docx.parts;
}

function wordBodyWithEdits(docx, edits) {
  const boxes = docx.textBoxes.get(DOCX_DOCUMENT);
  const targets = [...docx.paragraphs, ...boxes.flatMap(({ fragments }) => fragments)];
  return updatedPart(docx.xml, true, targets, docx, edits);
}

function afterBodyRewrite(docx, edits, xml) {
  const bytes = encoder.encode(xml);
  if (bytes.length > MAX_XML_BYTES) throw new Error("The edited Word document body exceeds the supported size.");
  const next = new Map();
  if (edits.has(WORD_REVIEW_PARTS)) next.set(WORD_REVIEW_PARTS, edits.get(WORD_REVIEW_PARTS));
  for (const [path, boxes] of docx.textBoxes) {
    if (path === DOCX_DOCUMENT) continue;
    for (const { fragments } of boxes) {
      for (const { id } of fragments) {
        if (edits.has(id)) next.set(id, edits.get(id));
      }
    }
  }
  next.set(WORD_BODY_STRUCTURE, deflateSync(bytes, { level: 1 }));
  return next;
}

export function editWordStructure(docx, edits, operation) {
  if (!docx.editable) return null;
  const result = changeWordParagraph(wordBodyWithEdits(docx, edits), operation);
  return result && { edits: afterBodyRewrite(docx, edits, result.xml), focus: result.focus };
}

export function editWordParagraphMarks(docx, edits, operation) {
  if (!docx.editable) return null;
  const xml = patchWordParagraphMarks(wordBodyWithEdits(docx, edits), operation);
  return xml && afterBodyRewrite(docx, edits, xml);
}

export function wordFormatEngineInput(docx, edits, operation) {
  const original = wordBodyWithEdits(docx, edits);
  const resolved = wordEngineOperation(original, operation);
  if (!resolved) return null;
  const bytes = zipOfficeParts({ ...docx.parts, [DOCX_DOCUMENT]: encoder.encode(original) });
  return bytes.length <= MAX_DOCX_BYTES ? { original, operation: resolved, bytes } : null;
}

export function wordFormatEngineCheckpoint(before, checkpoint, output) {
  const candidate = openDocx(output);
  const expected = decoder.decode(inflateSync(checkpoint));
  const edited = mergeWordEngineParagraph(before.original, expected, candidate.xml, before.operation);
  if (!edited) return null;
  const bytes = encoder.encode(edited);
  if (bytes.length > MAX_XML_BYTES) return null;
  return deflateSync(bytes, { level: 1 });
}

export function editWordComment(docx, edits, operation) {
  if (!docx.editable) return null;
  const result = addWordComment({ ...docx, xml: wordBodyWithEdits(docx, edits) }, operation);
  if (!result) return null;
  const next = afterBodyRewrite(docx, edits, result.xml);
  const previous = reviewParts(edits.get(WORD_REVIEW_PARTS));
  const parts = { ...Object.fromEntries(Object.entries(previous).map(([path, bytes]) => [path, decoder.decode(bytes)])), ...result.parts };
  for (const xml of Object.values(parts)) {
    if (encoder.encode(xml).length > MAX_XML_BYTES) throw new Error("The edited Word review part exceeds the supported size.");
  }
  next.set(WORD_REVIEW_PARTS, deflateSync(encoder.encode(JSON.stringify(parts)), { level: 1 }));
  return { edits: next, id: result.id };
}

export function editWordRevision(docx, edits, operation) {
  if (!docx.editable) return null;
  const xml = wordBodyWithEdits(docx, edits);
  const result = "accept" in operation ? resolveWordRevision(xml, operation) : trackWordRevision(xml, operation);
  return result && { edits: afterBodyRewrite(docx, edits, result.xml) };
}

export function wordPaginationBytes(docx, edits) {
  const parts = wordMeasurementParts(editedParts(docx, edits));
  return parts === docx.parts ? docx.bytes : zipSync(parts, { level: 0 });
}

export function docxPreviewBytes(docx, edits, transformParts) {
  const parts = editedParts(docx, edits);
  return zipSync(transformParts ? transformParts(parts) : parts, { level: 0 });
}

export function saveDocxCopy(docx, edits) {
  const parts = editedParts(docx, edits);
  if (parts === docx.parts) return docx.bytes;
  const output = zipOfficeParts(parts);
  if (output.length > MAX_DOCX_BYTES) throw new Error("The edited DOCX exceeds 512 MiB.");
  return output;
}

export async function saveWordDocument(docx, edits) {
  if (docx.bytes.length < 32 * 1024 * 1024 || !edits.size) return saveDocxCopy(docx, edits);
  const parts = editedParts(docx, edits);
  if (parts === docx.parts) return docx.bytes;
  const output = await updateOfficeArchive(docx.bytes, docx.parts, parts);
  if (output.length > MAX_DOCX_BYTES) throw new Error("The edited DOCX exceeds 512 MiB.");
  return output;
}
