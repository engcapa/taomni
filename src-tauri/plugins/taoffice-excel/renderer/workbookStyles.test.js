import { expect, it } from "vitest";
import { workbookSelectionStyle, workbookStylePatch } from "./workbookStyles.js";

it("distinguishes mixed appearance from matching or empty style across the selection", () => {
  const cells = [
    { row: 1, column: 1, style: { horizontalAlignment: "center", fillColor: "#ffe27a", bold: true } },
    { row: 1, column: 2, style: { horizontalAlignment: "center", bold: true } },
    { row: 1, column: 3, style: { horizontalAlignment: "right", textColor: "#d9363e", italic: true, fontFamily: "Arial", fontSize: 14, textWrapping: "wrap" } },
  ];
  const defaults = { fontFamily: "Calibri", fontSize: 11 };
  expect(workbookSelectionStyle(cells, { start: { row: 1, column: 1 }, end: { row: 1, column: 2 } }, defaults)).toEqual({
    fontFamily: { value: "Calibri", mixed: false },
    fontSize: { value: 11, mixed: false },
    bold: { value: true, mixed: false },
    italic: { value: null, mixed: false },
    strikethrough: { value: null, mixed: false },
    textColor: { value: null, mixed: false },
    fillColor: { value: null, mixed: true },
    horizontalAlignment: { value: "center", mixed: false },
    textWrapping: { value: null, mixed: false },
  });
  expect(workbookSelectionStyle(cells, { start: { row: 1, column: 1 }, end: { row: 1, column: 3 } }, defaults)).toEqual({
    fontFamily: { value: null, mixed: true },
    fontSize: { value: null, mixed: true },
    bold: { value: null, mixed: true },
    italic: { value: null, mixed: true },
    strikethrough: { value: null, mixed: false },
    textColor: { value: null, mixed: true },
    fillColor: { value: null, mixed: true },
    horizontalAlignment: { value: null, mixed: true },
    textWrapping: { value: null, mixed: true },
  });
});

it("validates font, boolean mark, and wrapping style patches", () => {
  expect(workbookStylePatch("bold", true)).toEqual({ bold: true });
  expect(workbookStylePatch("fontFamily", " Microsoft YaHei ")).toEqual({ fontFamily: "Microsoft YaHei" });
  expect(workbookStylePatch("fontSize", 14)).toEqual({ fontSize: 14 });
  expect(workbookStylePatch("textWrapping", "wrap")).toEqual({ textWrapping: "wrap" });
  expect(() => workbookStylePatch("fontSize", 4)).toThrow(/6 and 72/);
  expect(() => workbookStylePatch("textWrapping", "diagonal")).toThrow(/wrapping/);
});
