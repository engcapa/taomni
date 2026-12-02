import { fitPageScale } from "./pdfGeometry.js";

export const PDF_PAGE_INSET = 16;
const PAGE_GAP = 24;
const DEFAULT_SIZE = { width: 612, height: 792 };

export function measurePdfPages(layout, models, viewportWidth, zoom, viewRotation) {
  const firstSize = models.get(layout[0]?.number)?.size ?? DEFAULT_SIZE;
  let top = PDF_PAGE_INSET;
  return layout.map(({ number, rotation }) => {
    const model = models.get(number);
    const size = model?.size ?? firstSize;
    const angle = (rotation + viewRotation) % 360;
    const sideways = angle % 180 !== 0;
    const width = sideways ? size.height : size.width;
    const height = sideways ? size.width : size.height;
    const scale = zoom ?? fitPageScale(width, viewportWidth);
    const entry = { number, angle, top, scale, width: width * scale, height: height * scale, model };
    top += entry.height + PAGE_GAP;
    return entry;
  });
}

export function pdfPageAtOffset(pages, offset) {
  let lower = 0;
  let upper = pages.length - 1;
  while (lower < upper) {
    const middle = Math.ceil((lower + upper) / 2);
    if (pages[middle].top <= offset) lower = middle;
    else upper = middle - 1;
  }
  return lower;
}

export function pdfScrollAnchor(previous, next, offset) {
  const page = previous[pdfPageAtOffset(previous, offset + PDF_PAGE_INSET + 1)];
  const target = next.find(({ number }) => number === page?.number);
  if (!target) return offset;
  const distance = Math.max(0, offset + PDF_PAGE_INSET - page.top);
  const relative = Math.min(1, distance / page.height);
  return target.top + target.height * relative - PDF_PAGE_INSET;
}

export function pdfStripHeight(lastPage, viewportHeight) {
  if (!lastPage) return 0;
  return lastPage.top + Math.max(lastPage.height + PDF_PAGE_INSET, viewportHeight - PDF_PAGE_INSET);
}
