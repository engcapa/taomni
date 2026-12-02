import { describe, expect, it } from "vitest";
import { pdfTextQuad, textMarkupLine } from "./pdfTextMarkup.js";

const box = (left, top, right, bottom) => ({ left, top, right, bottom, width: right - left, height: bottom - top });
const pageBounds = box(100, 80, 300, 280);
const view = (rotation = 0) => ({
  rotation, width: 200, height: 200,
  convertToPdfPoint: (x, y) => ({
    0: [5 + x / 2, 115 - y / 2],
    90: [5 + y / 2, 15 + x / 2],
    180: [105 - x / 2, 15 + y / 2],
    270: [105 - y / 2, 115 - x / 2],
  })[rotation],
});

describe("PDF text markup geometry", () => {
  it("uses the PDF crop origin and clips selection rects to the paper", () => {
    expect(pdfTextQuad(box(80, 40, 140, 110), pageBounds, view()))
      .toEqual([5, 115, 25, 115, 5, 100, 25, 100]);
    expect(pdfTextQuad(box(20, 40, 80, 65), pageBounds, view())).toEqual([]);
  });

  it.each([
    [0, box(110, 100, 150, 120)],
    [90, box(260, 90, 280, 130)],
    [180, box(250, 240, 290, 260)],
    [270, box(120, 230, 140, 270)],
  ])("preserves PDF top, bottom and reading direction at %d°", (rotation, selected) => {
    expect(pdfTextQuad(selected, pageBounds, view(rotation)))
      .toEqual([10, 105, 30, 105, 10, 95, 30, 95]);
  });

  it("follows vertical text when the page and selected run have different orientations", () => {
    const quad = pdfTextQuad(box(110, 100, 130, 160), pageBounds, view(), -90);
    expect(quad).toEqual([10, 75, 10, 105, 20, 75, 20, 105]);
    const [[startX, startY], [endX, endY]] = textMarkupLine(quad, "underline").points;
    expect(startX).toBeCloseTo(19.2);
    expect(endX).toBeCloseTo(19.2);
    expect([startY, endY]).toEqual([75, 105]);
    expect(pdfTextQuad(box(110, 100, 130, 160), pageBounds, view(), 30)).toBeNull();
  });
});
