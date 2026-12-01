import { describe, expect, it } from "vitest";
import { countFittingRibbonGroups } from "./documentRibbonLayout.js";

describe("ribbon group fitting", () => {
  const widths = [148.5, 207.5, 125, 170, 184];

  it("keeps each complete group that fits into the actual available width", () => {
    expect(countFittingRibbonGroups(835, widths)).toBe(5);
    expect(countFittingRibbonGroups(834.5, widths)).toBe(4);
    expect(countFittingRibbonGroups(480.5, widths)).toBe(2);
  });

  it("preserves the group order when the leading group is wider than the ribbon", () => {
    expect(countFittingRibbonGroups(148, [149, 24])).toBe(0);
    expect(countFittingRibbonGroups(0, [])).toBe(0);
  });
});
