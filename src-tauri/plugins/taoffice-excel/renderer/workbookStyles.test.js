import { expect, it } from "vitest";
import { workbookBorderStyles, workbookSelectionStyle, workbookStylePatch } from "./workbookStyles.js";

it("distinguishes mixed appearance from matching or empty style across the selection", () => {
  const cells = [
    { row: 1, column: 1, style: { horizontalAlignment: "center", fillColor: "#ffe27a", bold: true, underline: true } },
    { row: 1, column: 2, style: { horizontalAlignment: "center", bold: true, verticalAlignment: "bottom" } },
    { row: 1, column: 3, style: { horizontalAlignment: "right", textColor: "#d9363e", italic: true, fontFamily: "Arial", fontSize: 14, textWrapping: "wrap" } },
  ];
  const defaults = { fontFamily: "Calibri", fontSize: 11 };
  expect(workbookSelectionStyle(cells, { start: { row: 1, column: 1 }, end: { row: 1, column: 2 } }, defaults)).toEqual({
    fontFamily: { value: "Calibri", mixed: false },
    fontSize: { value: 11, mixed: false },
    bold: { value: true, mixed: false },
    italic: { value: null, mixed: false },
    underline: { value: null, mixed: true },
    strikethrough: { value: null, mixed: false },
    textColor: { value: null, mixed: false },
    fillColor: { value: null, mixed: true },
    horizontalAlignment: { value: "center", mixed: false },
    verticalAlignment: { value: "bottom", mixed: false },
    textWrapping: { value: null, mixed: false },
  });
  expect(workbookSelectionStyle(cells, { start: { row: 1, column: 1 }, end: { row: 1, column: 3 } }, defaults)).toEqual({
    fontFamily: { value: null, mixed: true },
    fontSize: { value: null, mixed: true },
    bold: { value: null, mixed: true },
    italic: { value: null, mixed: true },
    underline: { value: null, mixed: true },
    strikethrough: { value: null, mixed: false },
    textColor: { value: null, mixed: true },
    fillColor: { value: null, mixed: true },
    horizontalAlignment: { value: null, mixed: true },
    verticalAlignment: { value: "bottom", mixed: false },
    textWrapping: { value: null, mixed: true },
  });
});

it("validates font, boolean mark, and wrapping style patches", () => {
  expect(workbookStylePatch("bold", true)).toEqual({ bold: true });
  expect(workbookStylePatch("underline", false)).toEqual({ underline: false });
  expect(workbookStylePatch("verticalAlignment", "top")).toEqual({ verticalAlignment: "top" });
  expect(workbookStylePatch("border", "outer")).toEqual({ border: { preset: "outer", style: "solid" } });
  expect(workbookStylePatch("border", { preset: "outer", style: "double", color: "#D9363E" }))
    .toEqual({ border: { preset: "outer", style: "double", color: "#d9363e" } });
  expect(workbookStylePatch("border", { preset: "bottom", style: "dashed", color: null }))
    .toEqual({ border: { preset: "bottom", style: "dashed" } });
  expect(workbookStylePatch("border", { preset: "none", style: "dashed", color: "#2f6fed" }))
    .toEqual({ border: { preset: "none", style: "dashed" } });
  expect(workbookStylePatch("fontFamily", " Microsoft YaHei ")).toEqual({ fontFamily: "Microsoft YaHei" });
  expect(workbookStylePatch("fontSize", 14)).toEqual({ fontSize: 14 });
  expect(workbookStylePatch("textWrapping", "wrap")).toEqual({ textWrapping: "wrap" });
  expect(() => workbookStylePatch("fontSize", 4)).toThrow(/6 and 72/);
  expect(() => workbookStylePatch("textWrapping", "diagonal")).toThrow(/wrapping/);
  expect(() => workbookStylePatch("verticalAlignment", "center")).toThrow(/vertical alignment/);
  expect(() => workbookStylePatch("border", "delete")).toThrow(/border preset/);
  expect(() => workbookStylePatch("border", { preset: "outer", style: "dotted", color: "red" })).toThrow(/six-digit color/);
  expect(() => workbookStylePatch("border", { preset: "outer", style: "toString", color: null })).toThrow(/border line style/);
});

it("paints each shared worksheet edge once and uses the document color when provided", () => {
  const thin = { style: "Thin", color: null };
  const custom = { style: "Dotted", color: { Rgb: "#123ABC" } };
  const stroke = "1px solid var(--taomni-text)";
  expect(workbookBorderStyles({ left: thin, top: thin, right: custom, bottom: thin }, { right: thin }, { bottom: thin }))
    .toEqual({ "--taoffice-excel-border-right": "1px dotted #123abc", "--taoffice-excel-border-bottom": stroke });
  expect(workbookBorderStyles({ left: thin, top: thin }, undefined, undefined))
    .toEqual({ "--taoffice-excel-border-top": stroke, "--taoffice-excel-border-left": stroke });
});
