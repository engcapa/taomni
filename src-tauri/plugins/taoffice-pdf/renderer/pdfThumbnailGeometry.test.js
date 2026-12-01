import { describe, expect, it } from "vitest";
import { thumbnailScale, thumbnailTarget } from "./pdfThumbnailGeometry.js";

describe("PDF thumbnail strip", () => {
  it("fits the page ratio into a bounded bitmap at either rotation", () => {
    expect(thumbnailScale(600, 800)).toBeCloseTo(112 / 800);
    expect(thumbnailScale(800, 600)).toBeCloseTo(96 / 800);
    expect(thumbnailScale(800, 600, 4)).toBeCloseTo(192 / 800);
    expect(thumbnailScale(0, 600)).toBeNull();
  });

  it("keeps keyboard movement inside the document", () => {
    expect(thumbnailTarget("ArrowUp", 1, 12)).toBe(1);
    expect(thumbnailTarget("ArrowDown", 7, 12)).toBe(8);
    expect(thumbnailTarget("End", 7, 12)).toBe(12);
    expect(thumbnailTarget("PageDown", 10, 12)).toBe(12);
    expect(thumbnailTarget("PageUp", 8, 12)).toBe(3);
    expect(thumbnailTarget("Tab", 7, 12)).toBeNull();
  });
});
