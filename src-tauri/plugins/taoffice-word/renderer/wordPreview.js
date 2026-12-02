import { parseAsync, renderDocument } from "docx-preview";
import findHighlights from "./wordFindHighlight.css?inline";
import { layoutWordPreviewSections, prepareWordPreviewSections } from "./wordPreviewSections.js";
import { renderWordPreviewDecorations } from "./wordPreviewDecorations.js";

const options = {
  className: "taoffice-word-page",
  ignoreFonts: true,
  renderAltChunks: false,
  useBase64URL: true,
};

export async function renderWordPreview(bytes) {
  const file = await parseAsync(bytes, options);
  const alternate = file.settingsPart?.settings?.evenAndOddHeaders ?? false;
  const sections = prepareWordPreviewSections(file, alternate);
  const replaceDecorations = alternate || sections.some(({ titlePage }) => titlePage);
  const bodyOptions = replaceDecorations ? { ...options, renderHeaders: false, renderFooters: false } : options;
  const nodes = await renderDocument(file, bodyOptions);
  const content = document.createElement("div");
  content.append(...nodes);
  const layout = layoutWordPreviewSections(content, sections, options.className);
  if (replaceDecorations) await renderWordPreviewDecorations(file, options, layout, alternate);
  for (const anchor of content.querySelectorAll("a[href]")) {
    if (!anchor.getAttribute("href").startsWith("#")) anchor.removeAttribute("href");
  }
  const policy = "default-src 'none'; img-src data:; font-src data:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'";
  return '<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="'
    + policy + '"><style>' + findHighlights + '</style></head><body style="margin:0">' + content.innerHTML + "</body></html>";
}
