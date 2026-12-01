import { describe, expect, it } from "vitest";
import { clampSlideZoom, fitSlideZoom, slideSize, stepSlideZoom } from "./slideZoom.js";

describe("PowerPoint Normal view scale", () => {
  it("uses the OOXML slide dimensions for the actual size", () => {
    expect(slideSize(12192000, 6858000)).toEqual({ width: 1280, height: 720 });
    expect(slideSize(9144000, 6858000)).toEqual({ width: 960, height: 720 });
  });

  it("fits both axes without stretching wide and portrait slides", () => {
    const viewport = { width: 956, height: 548 };
    expect(fitSlideZoom({ width: 1280, height: 720 }, viewport)).toBe(74);
    expect(fitSlideZoom({ width: 720, height: 1280 }, viewport)).toBe(42);
    expect(fitSlideZoom({ width: 1280, height: 720 }, { width: 16, height: 40 })).toBe(1);
  });

  it("steps up and down from the actual fit value and clamps explicit percentages", () => {
    expect(stepSlideZoom(84, 1)).toBe(90);
    expect(stepSlideZoom(84, -1)).toBe(80);
    expect(stepSlideZoom(10, -1)).toBe(10);
    expect(stepSlideZoom(8, 1)).toBe(10);
    expect(stepSlideZoom(400, 1)).toBe(400);
    expect(clampSlideZoom(0)).toBe(10);
    expect(clampSlideZoom(1000)).toBe(400);
  });
});
