import { deflateSync, inflateSync, unzipSync, zipSync } from "fflate";
import { editableParagraphs, patchParagraphs } from "./wordXml.js";
import { patchWordFormatting, wordFormatting } from "./wordFormatting.js";
import { defaultHeaderPaths, readWordTextBoxes } from "./wordTextBoxes.js";
import { changeWordParagraph } from "./wordParagraphStructure.js";

export const MAX_DOCX_BYTES = 16 * 1024 * 1024;
const MAX_EXPANDED_BYTES = 64 * 1024 * 1024;
const MAX_XML_BYTES = 8 * 1024 * 1024;
const MAX_PARTS = 2048;
const DOCX_DOCUMENT = "word/document.xml";
export const WORD_BODY_STRUCTURE = "word/body";
const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
const encoder = new TextEncoder();

export function openDocx(bytes) {
  if (bytes.length > MAX_DOCX_BYTES) throw new Error("DOCX preview is limited to 16 MiB.");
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
      if (expanded > MAX_EXPANDED_BYTES || names.size > MAX_PARTS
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
  const signed = [...names].some((name) => name.startsWith("_xmlsignatures/"));
  return documentWithBody({ bytes, parts, editable: !protection && !signed }, xml);
}

function documentWithBody(docx, xml) {
  const { parts, editable } = docx;
  const paragraphs = editableParagraphs(xml);
  const headerPaths = editable && Object.keys(parts).some((path) => /^word\/header.*\.xml$/u.test(path))
    ? defaultHeaderPaths(wordFormatting(xml), parts) : [];
  const textBoxes = new Map();
  if (editable) {
    textBoxes.set(DOCX_DOCUMENT, readWordTextBoxes(xml, DOCX_DOCUMENT));
    for (const path of new Set(headerPaths.filter((path) => path && parts[path]))) {
      textBoxes.set(path, readWordTextBoxes(decoder.decode(parts[path]), path));
    }
  }
  return { ...docx, xml, paragraphs: editable ? paragraphs : [], textBoxes, headerPaths };
}

export function wordDocumentForStructure(docx, structure) {
  return structure ? documentWithBody(docx, decoder.decode(inflateSync(structure))) : docx;
}

function updatedPart(original, body, targets, docx, edits) {
  targets.sort((a, b) => a.spans[0].tagStart - b.spans[0].tagStart);
  const text = patchParagraphs(original, targets, edits);
  return body ? patchWordFormatting(text, edits, docx.paragraphs) : text;
}

function editedParts(originalDocx, edits) {
  const docx = wordDocumentForStructure(originalDocx, edits.get(WORD_BODY_STRUCTURE));
  if (!edits.size) return docx.parts;
  if (!originalDocx.editable) throw new Error("The DOCX is protected.");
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

export function editWordStructure(docx, edits, operation) {
  if (!docx.editable) return null;
  const boxes = docx.textBoxes.get(DOCX_DOCUMENT);
  const targets = [...docx.paragraphs, ...boxes.flatMap(({ fragments }) => fragments)];
  const body = updatedPart(docx.xml, true, targets, docx, edits);
  const result = changeWordParagraph(body, operation);
  if (!result) return null;
  const bytes = encoder.encode(result.xml);
  if (bytes.length > MAX_XML_BYTES) throw new Error("The edited Word document body exceeds the supported size.");
  const next = new Map();
  for (const [path, boxes] of docx.textBoxes) {
    if (path === DOCX_DOCUMENT) continue;
    for (const { fragments } of boxes) {
      for (const { id } of fragments) {
        if (edits.has(id)) next.set(id, edits.get(id));
      }
    }
  }
  next.set(WORD_BODY_STRUCTURE, deflateSync(bytes, { level: 1 }));
  return { edits: next, focus: result.focus };
}

export function docxPreviewBytes(docx, edits) {
  return zipSync(editedParts(docx, edits), { level: 0 });
}

export function saveDocxCopy(docx, edits) {
  const parts = editedParts(docx, edits);
  if (parts === docx.parts) return docx.bytes;
  const output = zipSync(parts);
  if (output.length > MAX_DOCX_BYTES) throw new Error("The edited DOCX exceeds 16 MiB.");
  return output;
}
