import { prepareDrawioModel } from "../../../../src-tauri/crates/taomni-plugin-api/frontend/drawio/drawioProjection";
export { drawioPlainText } from "../../../../src-tauri/crates/taomni-plugin-api/frontend/drawio/drawioProjection";
import { type DrawioPage } from "./drawioCodec";
import { renderInDrawioFrame } from "./drawioFrameClient";
import { safeDrawioSvg } from "./drawioLabels";
import { svgGeometry } from "./docxImages";

export interface DrawioPreview { svg: string; width: number; height: number; warnings: string[]; missingImages: number }
const importedPages = new WeakMap<HTMLElement, DrawioPage>();
export function rememberDrawio(element: HTMLElement, page: DrawioPage): void { importedPages.set(element, page); }
export function renderedDrawioPage(element: HTMLElement): DrawioPage | undefined { return importedPages.get(element); }

export function safeDrawioModel(page: DrawioPage, rich = true): Element {
  return prepareDrawioModel(page, rich).model;
}

export async function renderDrawioPage(page: DrawioPage, rich = true): Promise<DrawioPreview> {
  const { model, missingImages } = prepareDrawioModel(page, rich);
  const svg = safeDrawioSvg(await renderInDrawioFrame(model, rich));
  const warnings: string[] = [];
  if (Array.from(page.model.querySelectorAll("mxCell")).some((cell) => /shape=mxgraph\./.test(cell.getAttribute("style") || ""))) warnings.push("Some custom stencils require assets outside the bundled viewer. Original draw.io data is retained.");
  return { svg: new XMLSerializer().serializeToString(svg), ...svgGeometry(svg), warnings, missingImages };
}
