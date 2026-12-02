import { describe, expect, it } from "vitest";
import { measurePdfPages, pdfPageAtOffset, pdfScrollAnchor, pdfStripHeight, PDF_PAGE_INSET } from "./pdfPageStrip.js";

const layout = [
  { number: 2, rotation: 90 },
  { number: 1, rotation: 0 },
  { number: 3, rotation: 0 },
];
const models = new Map([
  [1, { size: { width: 600, height: 800 } }],
  [2, { size: { width: 600, height: 400 } }],
]);

describe("continuous PDF page layout", () => {
  it("fits mixed page sizes and applies view and saved rotations independently", () => {
    const pages = measurePdfPages(layout, models, 632, null, 0);
    expect(pages).toMatchObject([
      { number: 2, scale: 1.5, width: 600, height: 900, top: 16 },
      { number: 1, scale: 1, width: 600, height: 800, top: 940 },
      { number: 3, scale: 1, width: 600, height: 400, top: 1764 },
    ]);
    const rotated = measurePdfPages(layout, models, 632, 1, 90);
    expect(rotated[0]).toMatchObject({ angle: 180, width: 600, height: 400 });
    expect(rotated[1]).toMatchObject({ angle: 90, width: 800, height: 600 });
  });

  it("preserves the selected source page and its relative offset after resize or reorder", () => {
    const pages = measurePdfPages(layout, models, 632, 1, 0);
    const offset = pages[1].top + pages[1].height / 4 - PDF_PAGE_INSET;
    expect(pdfPageAtOffset(pages, offset + PDF_PAGE_INSET)).toBe(1);
    const changed = measurePdfPages([layout[1], layout[0]], models, 632, 2, 0);
    expect(pdfScrollAnchor(pages, changed, offset)).toBe(400);
    expect(pdfPageAtOffset(changed, 400 + PDF_PAGE_INSET)).toBe(0);
  });

  it("preserves the active page across subpixel scrollTop truncation at a page top", () => {
    const pages = measurePdfPages(layout, models, 632, 1, 0);
    const truncated = pages[1].top - PDF_PAGE_INSET - 0.5;
    const changed = measurePdfPages(layout, models, 632, 1.5, 0);
    expect(pdfScrollAnchor(pages, changed, truncated)).toBe(changed[1].top - PDF_PAGE_INSET);
  });

  it("provides enough trailing space to navigate to a short last page", () => {
    const pages = measurePdfPages(layout, models, 632, 1, 0);
    const last = pages.at(-1);
    expect(pdfStripHeight(last, 900) - 900).toBe(last.top - PDF_PAGE_INSET);
    expect(pdfStripHeight(last, 200)).toBe(last.top + last.height + PDF_PAGE_INSET);
  });
});
