import { normalizeViewerText, viewerTextForDisk, type ViewerDocument } from "../../../lib/viewer";

export const EDIT_LIMIT = 4 * 1024 * 1024;

export function decodeText(raw: string) {
  const bom = raw.startsWith("\uFEFF");
  const content = normalizeViewerText(bom ? raw.slice(1) : raw);
  const separators = raw.match(/\r\n?|\n/g) ?? [];
  return { bom, separators, content };
}

export function encodeText(format: ReturnType<typeof decodeText>, content: string) {
  let line = 0;
  const fallback = format.separators[0] ?? "\n";
  return (format.bom ? "\uFEFF" : "") + content.replace(/\n/g, () => format.separators[line++] ?? fallback);
}

export function editorSnapshot(doc: ViewerDocument) {
  const eol = doc.eol === "CR" ? "\r" : doc.eol === "CRLF" ? "\r\n" : "\n";
  const text = doc.eol === "mixed" ? viewerTextForDisk(doc) : doc.content.replace(/\n/g, eol);
  return (doc.bom ? "\uFEFF" : "") + text;
}
