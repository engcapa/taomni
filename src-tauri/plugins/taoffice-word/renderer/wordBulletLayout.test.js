import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { editWordStructure, openDocx, saveDocxCopy } from "./docxPackage.js";
import { wordBulletLayout } from "./wordBulletLayout.js";
import { wordFormatting } from "./wordFormatting.js";
import { wordStyleCatalog } from "./wordParagraphMarks.js";

const original = readFileSync("qa-ui-auto-tests/fixtures/taoffice/project-costs.docx");

function bullets(doc) {
  const model = wordFormatting(doc.xml);
  return wordBulletLayout(doc.parts, model, wordStyleCatalog(doc.parts["word/styles.xml"], model, doc.parts));
}

describe("Microsoft cost table deliverables", () => {
  it("shows the bullet and hanging indent without adding a character to the item text", () => {
    const doc = openDocx(original);
    const markers = bullets(doc);
    expect(markers.size).toBe(14);
    expect(markers.get(6)).toEqual({ glyph: "•", indent: 720, hanging: 360 });
    expect(doc.paragraphs.find(p => p.index === 6).text).toMatch(/^Vision/);
  });

  it("continues the list inside its cell and ends it on an empty item", () => {
    const doc = openDocx(original);
    const end = doc.paragraphs.find(p => p.index === 6).text.length;
    const split = editWordStructure(doc, new Map(), { kind: "split", index: 6, start: end, end });
    expect(split.focus).toEqual({ index: 7, caret: 0 });
    const saved = openDocx(saveDocxCopy(doc, split.edits));
    expect(bullets(saved).size).toBe(15);
    expect(bullets(saved).get(7)).toEqual(bullets(saved).get(6));
    const leave = editWordStructure(saved, new Map(), { kind: "split", index: 7, start: 0, end: 0 });
    expect(leave.focus).toEqual({ index: 7, caret: 0 });
    const ended = openDocx(saveDocxCopy(saved, leave.edits));
    expect(bullets(ended).has(7)).toBe(false);
    expect(bullets(ended).size).toBe(14);
    expect(ended.parts["word/numbering.xml"]).toEqual(doc.parts["word/numbering.xml"]);
  });
});
