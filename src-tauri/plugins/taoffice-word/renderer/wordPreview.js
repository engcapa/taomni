import { parseAsync, renderDocument } from "docx-preview";
import { wordPreviewImageLoader } from "./wordPictures.js";
import { docxPreviewBytes } from "./docxPackage.js";
import { markWordPageFields } from "./wordPageFields.js";
import { wordFormatting } from "./wordFormatting.js";
import findHighlights from "./wordFindHighlight.css?inline";
import { collectWordPreviewSheets, numberWordPreviewSheets, prepareWordPreviewSections } from "./wordPreviewSections.js";
import { flowWordPreviewSheets, wordPreviewFlowStyle } from "./wordPreviewFlow.js";
import { measureWordPreview } from "./wordPreviewMeasure.js";
import { renderWordPreviewDecorations } from "./wordPreviewDecorations.js";

const options = {
  className: "taoffice-word-page",
  ignoreFonts: true,
  renderAltChunks: false,
  useBase64URL: true,
};
const policy = "default-src 'none'; img-src data:; font-src data:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'";

function removeExternalLinks(content) {
  for (const anchor of content.querySelectorAll("a[href]")) {
    if (!anchor.getAttribute("href").startsWith("#")) anchor.removeAttribute("href");
  }
}

export async function renderWordPreview(docx, edits = new Map(), signal) {
  signal?.throwIfAborted();
  const fields = new Map();
  const { ns } = wordFormatting(docx.xml);
  const bytes = docxPreviewBytes(docx, edits, (parts) => markWordPageFields(parts, ns, fields));
  const file = await parseAsync(bytes, options);
  signal?.throwIfAborted();
  file.loadDocumentImage = wordPreviewImageLoader(docx.parts, file.loadDocumentImage.bind(file));
  const alternate = file.settingsPart?.settings?.evenAndOddHeaders ?? false;
  const sections = prepareWordPreviewSections(file);
  const nodes = await renderDocument(file, { ...options, renderHeaders: false, renderFooters: false });
  const content = document.createElement("div");
  const style = document.createElement("style");
  style.textContent = wordPreviewFlowStyle;
  content.append(...nodes, style);
  removeExternalLinks(content);
  const pagination = collectWordPreviewSheets(content, sections, options.className);
  const sheets = await measureWordPreview(content, policy, signal,
    (attached) => attached ? flowWordPreviewSheets(pagination) : pagination.sheets);
  signal?.throwIfAborted();
  const layout = numberWordPreviewSheets(sheets, sections);
  await renderWordPreviewDecorations(file, options, layout, alternate, fields);
  removeExternalLinks(content);
  return '<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="'
    + policy + '"><style>' + findHighlights + '</style></head><body style="margin:0">' + content.innerHTML + "</body></html>";
}
