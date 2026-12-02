import { readFileSync } from "node:fs";
import { unzipSync, zipSync } from "fflate";
import { expect, it } from "vitest";
import { openPresentation, presentationPreviewBytes, savePresentationCopy } from "./presentationPackage.js";
import { canvasTextBoxes } from "./presentationTextBoxes.js";
import { slideParagraphAlignmentKey } from "./slideParagraphAlignment.js";
import { slideListMarkers, slideParagraphListEdit, slideParagraphListKey } from "./slideParagraphList.js";
import { patchSlideText, slideParagraphs } from "./slideText.js";

const sourceFile = "qa-ui-auto-tests/fixtures/taoffice/ppt-review.pptx";
const slideFile = "ppt/slides/slide1.xml";
const decoder = new TextDecoder();
const encoder = new TextEncoder();

function textBox(presentation) {
  const slide = presentation.slides[0];
  return canvasTextBoxes(presentation, slide).find(({ paragraphs }) =>
    paragraphs.some(({ text }) => text === "Pilot moves with approval"));
}

it("writes default bullet progressions into the target slide and leaves the other package parts byte-identical", () => {
  const source = openPresentation(readFileSync(sourceFile));
  const box = textBox(source);
  const [paragraph] = box.paragraphs;
  const current = box.paragraphStyles.get(paragraph.id).list;
  const key = slideParagraphListKey(paragraph.id);
  const alignment = slideParagraphAlignmentKey(paragraph.id);
  expect(current).toMatchObject({ kind: "none", left: 0, indent: 0 });
  for (const [kind, marker, indent] of [["bullet", "•", 342900], ["number", "1.", 457200]]) {
    const list = slideParagraphListEdit(current, kind);
    const edits = new Map([[key, list], [alignment, "ctr"]]);
    expect(slideListMarkers(box.paragraphStyles, edits)[0]).toMatchObject({ text: marker, left: indent, indent: -indent });
    for (const bytes of [savePresentationCopy(source, edits), presentationPreviewBytes(source, edits)]) {
      const reopened = openPresentation(bytes);
      const reopenedBox = textBox(reopened);
      expect(reopenedBox.frame).toEqual(box.frame);
      expect(reopenedBox.paragraphs.map(({ text }) => text)).toEqual(box.paragraphs.map(({ text }) => text));
      expect(reopenedBox.paragraphStyles.get(paragraph.id).alignment).toBe("ctr");
      expect(slideListMarkers(reopenedBox.paragraphStyles, new Map())[0]).toMatchObject({
        text: marker, kind, left: indent, indent: -indent,
      });
      for (const [path, content] of Object.entries(source.parts)) {
        if (path !== slideFile) expect(reopened.parts[path], path).toEqual(content);
      }
    }
  }
});

it("honors inherited numbering and keeps level, typeface, tabs, spacing and existing run markup when clearing it", () => {
  const parts = unzipSync(readFileSync(sourceFile));
  const original = decoder.decode(parts[slideFile]);
  const local = '<a:pPr lvl="1" marR="31200"><a:lnSpc><a:spcPct val="110000"/></a:lnSpc>'
    + '<a:buClr><a:srgbClr val="AA1020"/></a:buClr><a:buSzPct val="80000"/>'
    + '<a:tabLst><a:tab pos="152400"/></a:tabLst></a:pPr>';
  const listStyle = '<a:lstStyle><a:lvl2pPr marL="762000" indent="-228600">'
    + '<a:buFont typeface="Arial"/><a:buAutoNum type="romanLcParenR" startAt="4"/></a:lvl2pPr></a:lstStyle>';
  const slide = original.replace(/(<p:cNvPr id="3"[\s\S]*?<p:txBody>[\s\S]*?)<a:lstStyle\/><a:p><a:pPr[^>]*><a:buNone\/><\/a:pPr>/u,
    "$1" + listStyle + "<a:p>" + local);
  expect(slide).not.toBe(original);
  parts[slideFile] = encoder.encode(slide);
  const source = openPresentation(zipSync(parts));
  const box = textBox(source);
  const [paragraph] = box.paragraphs;
  const current = box.paragraphStyles.get(paragraph.id).list;
  expect(slideListMarkers(box.paragraphStyles, new Map())[0]).toMatchObject({
    text: "iv)", level: 1, kind: "number", left: 762000, indent: -228600, right: 31200,
    color: { value: "#AA1020" }, size: { type: "buSzPct", value: 80000 }, font: "Arial",
  });
  const cleared = savePresentationCopy(source, new Map([[slideParagraphListKey(paragraph.id), slideParagraphListEdit(current, "none")]]));
  const reopened = openPresentation(cleared);
  const after = reopened.slides[0].xml;
  expect(after).toBe(slide.replace(local, local.replace('marR="31200"', 'marR="31200" marL="533400" indent="0"')
    .replace("<a:tabLst>", "<a:buNone/><a:tabLst>")));
  const reopenedBox = textBox(reopened);
  expect(slideListMarkers(reopenedBox.paragraphStyles, new Map())[0]).toMatchObject({
    kind: "none", level: 1, left: 533400, indent: 0, right: 31200,
  });
});

it("continues independent numbering per list level and restarts on an explicit start or an intervening plain paragraph", () => {
  const kinds = [
    ["number", 0, "arabicPeriod", null], ["number", 1, "alphaLcParenBoth", null],
    ["number", 1, "alphaLcParenBoth", 4], ["number", 0, "arabicPeriod", null],
    ["none", 0, "arabicPeriod", null], ["number", 0, "arabicPeriod", null],
  ];
  const styles = new Map(kinds.map(([kind, level, scheme, start], i) => [i, { list: { kind, level, scheme, start } }]));
  expect(slideListMarkers(styles, new Map()).map(({ text }) => text)).toEqual(["1.", "(a)", "(d)", "2.", undefined, "1."]);
});

it("inserts strict-namespace list properties on a plain paragraph and rejects malformed list changes", () => {
  const ns = 'xmlns:p="http://purl.oclc.org/ooxml/presentationml/main" xmlns:d="http://purl.oclc.org/ooxml/drawingml/main"';
  const xml = "<p:sld " + ns + "><p:cSld><p:spTree><p:sp><p:txBody><d:p><d:r><d:t>List item</d:t></d:r>"
    + "</d:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>";
  const paragraph = { ...slideParagraphs(xml).paragraphs[0], id: "p" };
  const key = slideParagraphListKey("p");
  expect(patchSlideText(xml, [paragraph], new Map([[key, slideParagraphListEdit(undefined, "bullet")]])))
    .toBe(xml.replace("<d:r>", '<d:pPr marL="342900" indent="-342900"><d:buChar char="•"/></d:pPr><d:r>'));
  for (const change of [{ kind: "number" }, { kind: "number", left: -1, indent: 0 }, { kind: "bad", left: 0, indent: 0 }]) {
    expect(() => patchSlideText(xml, [paragraph], new Map([[key, change]]))).toThrow("Invalid PowerPoint paragraph list.");
  }
});
