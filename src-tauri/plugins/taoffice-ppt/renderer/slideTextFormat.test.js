import { readFileSync } from "node:fs";
import { unzipSync } from "fflate";
import { expect, it } from "vitest";
import { openPresentation, presentationPreviewBytes, savePresentationCopy } from "./presentationPackage.js";
import { patchSlideText, slideParagraphs } from "./slideText.js";
import {
  canMarkSlideText, replaceStyledSlideText, richSlideText, setSlideFontSize, setSlideMark,
  slideEditText, slideMark, slideRunPointSize, slideSelectedFontSize, slideSelectedMark,
} from "./slideTextFormat.js";

const fixture = new Uint8Array(readFileSync("qa-ui-auto-tests/fixtures/taoffice/ppt-review.pptx"));
const range = (start, end) => ({ start, end });

function styles(paragraph, runs = richSlideText(paragraph)) {
  return runs.map((run) => [run.text, slideMark(paragraph, run, "bold"), slideMark(paragraph, run, "italic")]);
}

function xmlWithRuns(runs) {
  return '<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"'
    + ' xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:cSld><p:spTree><p:sp><p:txBody><a:p>'
    + runs + '</a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>';
}

it("splits partial mixed selections and preserves the rest of the PPTX package", () => {
  const source = openPresentation(fixture);
  const slide = source.slides[0];
  const paragraph = slide.paragraphs.find(({ text }) => text === "Pilot moves with approval");
  const runs = richSlideText(paragraph);
  const selection = range(4, 11);
  expect(slideSelectedMark(paragraph, runs, selection, "bold")).toBe("mixed");
  const bold = setSlideMark(paragraph, runs, selection, "bold", true);
  const italic = setSlideMark(paragraph, bold, selection, "italic", true);
  const expected = [
    ["Pilo", true, false], ["t ", true, true], ["moves", true, true],
    [" with", false, true], [" approval", false, false],
  ];
  expect(styles(paragraph, italic)).toEqual(expected);
  const edits = new Map([[paragraph.id, italic]]);
  const original = unzipSync(fixture);
  for (const updated of [presentationPreviewBytes(source, edits), savePresentationCopy(source, edits)]) {
    const zip = unzipSync(updated);
    expect(Object.keys(zip).sort()).toEqual(Object.keys(original).filter((part) => !part.endsWith("/")).sort());
    for (const part of Object.keys(zip)) if (part !== slide.path) expect(zip[part], part).toEqual(original[part]);
    const reopened = openPresentation(updated).slides[0];
    expect(styles(reopened.paragraphs.find(({ id }) => id === paragraph.id))).toEqual(expected);
    const targetRun = '<a:srgbClr val="163963"/></a:solidFill></a:rPr><a:t> approval</a:t>';
    expect(reopened.xml).toContain(targetRun);
    const before = slide.xml.indexOf("<a:r>", slide.xml.indexOf('name="Text 1"'));
    const after = slide.xml.indexOf("</p:txBody>", before);
    expect(reopened.xml.startsWith(slide.xml.slice(0, before))).toBe(true);
    expect(reopened.xml.endsWith(slide.xml.slice(after))).toBe(true);
  }
});

it("updates complete XML attributes while preserving prefixed attributes, nested properties and spacing", () => {
  const xml = xmlWithRuns('<a:pPr><a:defRPr b="true" i="1"/></a:pPr>\n'
    + '<a:r><a:rPr xmlns:x="urn:test" x:i="external" x:other=\'a b="quoted"\' b = \'1\'><a:latin typeface="Arial"/></a:rPr><a:t>Ab C</a:t></a:r>'
    + '<a:r><a:rPr i="0"/><a:t/></a:r>\n<a:r><a:t> &amp; D</a:t></a:r>');
  const [model] = slideParagraphs(xml).paragraphs;
  const paragraph = { ...model, id: "body" };
  const boldOff = setSlideMark(paragraph, richSlideText(paragraph), range(1, 6), "bold", false);
  const italicOff = setSlideMark(paragraph, boldOff, range(4, 6), "italic", false);
  const updated = patchSlideText(xml, [paragraph], new Map([["body", italicOff]]));
  expect(updated).toContain('x:i="external" x:other=\'a b="quoted"\' b = \'0\'><a:latin typeface="Arial"/></a:rPr>');
  expect(updated).toContain('<a:r><a:rPr i="0"/><a:t/></a:r>\n');
  expect(updated).toContain('<a:r><a:rPr b="0" i="0"/><a:t xml:space="preserve"> &amp;</a:t></a:r>');
  expect(styles(slideParagraphs(updated).paragraphs[0])).toEqual([
    ["A", true, true], ["b C", false, true], ["", true, false], [" &", false, false], [" D", true, true],
  ]);
});

it("keeps redistributed edits when the last character override is cleared", () => {
  const paragraph = { ...slideParagraphs(xmlWithRuns('<a:r><a:t></a:t></a:r><a:r><a:rPr i="1"/><a:t>A😀B</a:t></a:r>')).paragraphs[0], id: "x" };
  const text = paragraph.text;
  expect(canMarkSlideText(paragraph, text, range(2, 3))).toBe(false);
  expect(canMarkSlideText(paragraph, text, range(1, 3))).toBe(true);
  const original = richSlideText(paragraph);
  const marked = setSlideMark(paragraph, original, range(1, 3), "bold", true);
  const changed = replaceStyledSlideText(paragraph, marked, "A😀!B");
  expect(slideEditText(paragraph, changed)).toBe("A😀!B");
  expect(setSlideMark(paragraph, changed, range(1, 3), "bold", false)).toBe("A😀!B");
  const xml = xmlWithRuns('<a:r><a:t></a:t></a:r><a:r><a:rPr i="1"/><a:t>A😀B</a:t></a:r>');
  expect(() => patchSlideText(xml, [paragraph], new Map([["x", [
    { span: 1, text: "A\uD83D", bold: true }, { span: 1, text: "\uDE00B" },
  ]]]))).toThrow("Invalid PowerPoint text formatting.");
});

it("applies underline, strikethrough, and point font size to a partial selection and reopens cleanly", () => {
  const source = openPresentation(fixture);
  const slide = source.slides[0];
  const paragraph = slide.paragraphs.find(({ text }) => text === "Pilot moves with approval");
  const initialRuns = richSlideText(paragraph);
  const selection = range(0, 7);
  expect(slideSelectedFontSize(paragraph, initialRuns, selection)).toBe(22);

  const underlined = setSlideMark(paragraph, initialRuns, selection, "underline", true);
  const struck = setSlideMark(paragraph, underlined, selection, "strike", true);
  const sized = setSlideFontSize(paragraph, struck, selection, 28);
  expect(slideSelectedMark(paragraph, sized, selection, "underline")).toBe(true);
  expect(slideSelectedMark(paragraph, sized, selection, "strike")).toBe(true);
  expect(slideSelectedFontSize(paragraph, sized, selection)).toBe(28);
  expect(slideSelectedFontSize(paragraph, sized, range(0, 12))).toBe("mixed");

  const updated = savePresentationCopy(source, new Map([[paragraph.id, sized]]));
  const reopened = openPresentation(updated).slides[0];
  const target = reopened.paragraphs.find(({ id }) => id === paragraph.id);
  const runs = richSlideText(target);
  expect(runs.map((run) => [
    run.text,
    slideMark(target, run, "underline"),
    slideMark(target, run, "strike"),
    slideRunPointSize(target, run),
  ])).toEqual([
    ["Pilot ", true, true, 28],
    ["m", true, true, 28],
    ["oves with", false, false, 22],
    [" approval", false, false, 22],
  ]);
  expect(reopened.xml).toContain('sz="2800"');
  expect(reopened.xml).toContain('u="sng"');
  expect(reopened.xml).toContain('strike="sngStrike"');
  expect(reopened.parts).toBeUndefined();
  const zip = unzipSync(updated);
  const baseZip = unzipSync(fixture);
  for (const part of Object.keys(zip)) if (part !== slide.path) expect(zip[part], part).toEqual(baseZip[part]);
});
