import { expect, it } from "vitest";
import { workbookSelectionStyle } from "./workbookStyles.js";

it("distinguishes mixed appearance from matching or empty style across the selection", () => {
  const cells = [
    { row: 1, column: 1, style: { horizontalAlignment: "center", fillColor: "#ffe27a" } },
    { row: 1, column: 2, style: { horizontalAlignment: "center" } },
    { row: 1, column: 3, style: { horizontalAlignment: "right", textColor: "#d9363e" } },
  ];
  expect(workbookSelectionStyle(cells, { start: { row: 1, column: 1 }, end: { row: 1, column: 2 } })).toEqual({
    horizontalAlignment: { value: "center", mixed: false },
    textColor: { value: null, mixed: false },
    fillColor: { value: null, mixed: true },
  });
  expect(workbookSelectionStyle(cells, { start: { row: 1, column: 1 }, end: { row: 1, column: 3 } })).toEqual({
    horizontalAlignment: { value: null, mixed: true },
    textColor: { value: null, mixed: true },
    fillColor: { value: null, mixed: true },
  });
});
