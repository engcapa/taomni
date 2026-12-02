import { readFileSync } from "node:fs";
import { unzipSync, zipSync } from "fflate";
import { expect, it } from "vitest";
import { openPresentation, presentationPreviewBytes, savePresentationCopy } from "./presentationPackage.js";
import { canvasTextBoxes } from "./presentationTextBoxes.js";
import { slideParagraphAlignmentKey } from "./slideParagraphAlignment.js";
import { patchSlideText, slideParagraphs } from "./slideText.js";
import { richSlideText, setSlideMark } from "./slideTextFormat.js";

const fixture = (name) => readFileSync("qa-ui-auto-tests/fixtures/taoffice/" + name);
const decoder = new TextDecoder();
const encoder = new TextEncoder();
const firstSlide = "ppt/slides/slide1.xml";

it("writes only the selected paragraph property and composes with selected character formatting", () => {
  const parts = unzipSync(fixture("ppt-review.pptx"));
  const property = '<a:pPr indent="0" marL="0" algn = \'ctr\'>';
  const slideXml = decoder.decode(parts[firstSlide]).replace('<a:pPr indent="0" marL="0">', property);
  parts[firstSlide] = encoder.encode(slideXml);
  const source = openPresentation(zipSync(parts));
  const title = source.slides[0].paragraphs[0];
  const key = slideParagraphAlignmentKey(title.id);
  const edits = new Map([[key, "r"]]);

  expect(patchSlideText(slideXml, [title], new Map([[key, "ctr"]]))).toBe(slideXml);
  expect(() => patchSlideText(slideXml, [title], new Map([[key, "invalid"]])))
    .toThrow("Invalid PowerPoint paragraph alignment.");
  const aligned = openPresentation(savePresentationCopy(source, edits));
  expect(aligned.slides[0].xml).toBe(slideXml.replace(property, property.replace("'ctr'", "'r'")));

  const selectedText = setSlideMark(title, richSlideText(title), { start: 0, end: 9 }, "italic", true);
  edits.set(title.id, selectedText);
  for (const bytes of [savePresentationCopy(source, edits), presentationPreviewBytes(source, edits)]) {
    const reopened = openPresentation(bytes);
    const [editedTitle, adjacent] = reopened.slides[0].paragraphs;
    expect(editedTitle.properties.alignment).toBe("r");
    expect(editedTitle.spans.map(({ text, run }) => [text, run.properties?.attributes.i?.value]))
      .toEqual([["Quarterly", "1"], [" review", undefined]]);
    expect(adjacent.properties.alignment).toBeUndefined();
    expect(adjacent.text).toBe("Pilot moves with approval");
    for (const [path, content] of Object.entries(source.parts)) {
      if (path !== firstSlide) expect(reopened.parts[path], path).toEqual(content);
    }
  }
});

it("inserts a missing paragraph property before the first run and preserves other prefixes and elements", () => {
  const ns = 'xmlns:p="http://purl.oclc.org/ooxml/presentationml/main" xmlns:d="http://purl.oclc.org/ooxml/drawingml/main"';
  const xml = `<p:sld ${ns}><p:cSld><p:spTree><p:sp><p:txBody>
    <d:p><d:r><d:t>Align this paragraph</d:t></d:r><d:endParaRPr lang="en-US"/></d:p>
    <d:p><d:pPr algn="just"/><d:r><d:t>Keep this paragraph</d:t></d:r></d:p>
    </p:txBody></p:sp></p:spTree></p:cSld></p:sld>`;
  const paragraphs = slideParagraphs(xml).paragraphs.map((paragraph) => ({ ...paragraph, id: String(paragraph.index) }));
  const alignment = new Map([[slideParagraphAlignmentKey("0"), "ctr"]]);
  expect(patchSlideText(xml, paragraphs, alignment)).toBe(xml.replace("<d:p>", '<d:p><d:pPr algn="ctr"/>'));
  expect(slideParagraphs(xml.replace("<d:endParaRPr", "<d:pPr/><d:endParaRPr")).paragraphs)
    .toHaveLength(1);
});

it("uses slide-local list levels and inherited title alignment in editable text boxes", () => {
  const source = openPresentation(fixture("ppt-master-layout.pptx"));
  const titleSlide = source.slides[1];
  const title = titleSlide.paragraphs[0];
  const alignmentFor = (presentation) => {
    const slide = presentation.slides[1];
    const box = canvasTextBoxes(presentation, slide).find(({ id }) => id === title.shapeId);
    return box.paragraphStyles.get(title.id).alignment;
  };
  expect(alignmentFor(source)).toBe("ctr");

  const parts = { ...source.parts };
  const localStyle = '<a:lstStyle><a:lvl1pPr algn="r"/><a:lvl2pPr algn="l"/></a:lstStyle>';
  parts[titleSlide.path] = encoder.encode(titleSlide.xml.replace("<a:lstStyle/>", localStyle));
  expect(alignmentFor(openPresentation(zipSync(parts)))).toBe("r");

  const aligned = new Map([[slideParagraphAlignmentKey(title.id), "l"]]);
  expect(alignmentFor(openPresentation(savePresentationCopy(source, aligned)))).toBe("l");
});
