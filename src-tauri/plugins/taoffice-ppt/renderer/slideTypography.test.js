import { readFileSync } from "node:fs";
import { unzipSync, zipSync } from "fflate";
import { expect, it } from "vitest";
import { openPresentation, presentationPreviewBytes, savePresentationCopy } from "./presentationPackage.js";
import { canvasTextBoxes } from "./presentationTextBoxes.js";
import { patchSlideText, slideParagraphs } from "./slideText.js";
import {
  replaceStyledSlideText, richSlideText, setSlideFontColor, setSlideFontFamily, slideSelectedFontColor, slideSelectedFontFamily,
} from "./slideTextFormat.js";
import { slideColorCss, slideRunColor, slideRunFontFamily, slideFontSlots } from "./slideTypography.js";

const drawing = "http://schemas.openxmlformats.org/drawingml/2006/main";
const slideFile = "ppt/slides/slide1.xml";
const fixture = () => readFileSync("qa-ui-auto-tests/fixtures/taoffice/ppt-review.pptx");
const range = (start, end) => ({ start, end });

function textStyle(presentation) {
  const page = presentation.slides[0];
  const paragraph = page.paragraphs.find(({ text }) => text === "Pilot moves with approval");
  const box = canvasTextBoxes(presentation, page).find(({ id }) => id === paragraph.shapeId);
  return { paragraph, typography: box.paragraphStyles.get(paragraph.id).typography };
}

it("round-trips only the selected run ranges and resolves the document theme in both previews", () => {
  const source = openPresentation(fixture());
  const { paragraph, typography } = textStyle(source);
  const selection = range(0, 7);
  const original = richSlideText(paragraph);
  expect(slideSelectedFontFamily(paragraph, original, selection, typography)).toBe("Arial");
  expect(slideSelectedFontColor(paragraph, original, selection, typography)).toBe("#102742");
  expect(slideSelectedFontColor(paragraph, original, range(6, 23), typography)).toBe("mixed");
  expect(setSlideFontFamily(paragraph, original, selection, "Arial", typography)).toBe(paragraph.text);
  expect(setSlideFontColor(paragraph, original, selection, "#102742", typography)).toBe(paragraph.text);
  expect(slideColorCss("scheme:accent1", typography)).toBe("#4472C4");

  const family = setSlideFontFamily(paragraph, original, selection, "Times New Roman", typography);
  const color = setSlideFontColor(paragraph, family, selection, "scheme:accent1", typography);
  expect(replaceStyledSlideText(paragraph, color, "Pilot moves with approval!")).toContainEqual({
    span: 0, text: "Pilot ", fontFamily: "Times New Roman", fontColor: "scheme:accent1",
  });
  expect(setSlideFontColor(paragraph, color, selection, "#102742", typography)).toEqual(family);
  const edits = new Map([[paragraph.id, color]]);

  for (const bytes of [presentationPreviewBytes(source, edits), savePresentationCopy(source, edits)]) {
    const updated = openPresentation(bytes);
    const { paragraph: changed, typography: theme } = textStyle(updated);
    const runs = richSlideText(changed);
    expect(runs.map((run) => {
      const fill = slideRunColor(changed, run, theme);
      return [run.text, slideRunFontFamily(changed, run, theme), fill.value, slideColorCss(fill.value, theme)];
    })).toEqual([
      ["Pilot ", "Times New Roman", "scheme:accent1", "#4472C4"],
      ["m", "Times New Roman", "scheme:accent1", "#4472C4"],
      ["oves with", "Arial", "#102742", "#102742"],
      [" approval", "Arial", "#163963", "#163963"],
    ]);
    for (const [path, content] of Object.entries(source.parts)) {
      if (path !== slideFile) expect(updated.parts[path], path).toEqual(content);
    }
  }
});

it("writes font slots and fill in OOXML order while preserving other run features", () => {
  const xml = '<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="' + drawing + '">'
    + '<p:cSld><p:spTree><p:sp><p:txBody><a:p><a:pPr><a:defRPr><a:latin typeface="Arial"/></a:defRPr></a:pPr>'
    + '<a:r><a:rPr lang="zh-CN"><a:ln/><a:gradFill/><a:highlight><a:srgbClr val="FFFFFF"/></a:highlight>'
    + '<a:ea typeface="SimSun"/><a:hlinkClick xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:id="link"/>'
    + '</a:rPr><a:t>甲乙丙</a:t></a:r><a:r><a:rPr/><a:t>丁</a:t></a:r><a:r><a:t>戊</a:t></a:r>'
    + '</a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>';
  const paragraph = { ...slideParagraphs(xml).paragraphs[0], id: "p" };
  const runs = setSlideFontFamily(paragraph, richSlideText(paragraph), range(1, 5), '宋体 & "Quoted"');
  const color = setSlideFontColor(paragraph, runs, range(1, 5), "#D9363E");
  const changed = patchSlideText(xml, [paragraph], new Map([["p", color]]));
  const document = new DOMParser().parseFromString(changed, "application/xml");
  const [untouched, selected, emptyProperties, missingProperties] = document.getElementsByTagNameNS(drawing, "rPr");
  expect(untouched.querySelector("gradFill")).not.toBeNull();
  expect(Array.from(selected.children, ({ localName }) => localName)).toEqual([
    "ln", "solidFill", "highlight", "latin", "ea", "cs", "hlinkClick",
  ]);
  expect(selected.getAttribute("lang")).toBe("zh-CN");
  expect(selected.getElementsByTagNameNS(drawing, "hlinkClick")[0].getAttribute("r:id")).toBe("link");
  for (const node of [selected, emptyProperties, missingProperties]) {
    for (const slot of slideFontSlots) {
      expect(node.getElementsByTagNameNS(drawing, slot)[0].getAttribute("typeface")).toBe('宋体 & "Quoted"');
    }
    expect(node.getElementsByTagNameNS(drawing, "srgbClr")[0].getAttribute("val")).toBe("D9363E");
  }
  expect(slideParagraphs(changed).paragraphs[0].text).toBe("甲乙丙丁戊");
});

it("uses slide color-map overrides and keeps an inherited text fill observable", () => {
  const parts = unzipSync(fixture());
  const decoder = new TextDecoder();
  const slide = decoder.decode(parts[slideFile]).replace("<a:masterClrMapping/>", '<a:overrideClrMapping accent1="accent2"/>')
    .replaceAll('<a:solidFill><a:srgbClr val="102742"/></a:solidFill>', "");
  parts[slideFile] = new TextEncoder().encode(slide);
  const source = openPresentation(zipSync(parts));
  const { paragraph, typography } = textStyle(source);
  expect(slideColorCss("scheme:accent1", typography)).toBe("#ED7D31");
  const inherited = slideRunColor(paragraph, { span: 0 }, typography);
  expect(inherited.value).toBe("scheme:tx1");
  expect(slideColorCss(inherited.value, typography)).toBe("#000000");
  expect(slideColorCss("#102030", typography, [{ type: "alpha", amount: 0.5 }])).toBe("rgba(16, 32, 48, 0.5)");
});
