import { readFileSync } from "node:fs";
import { strFromU8 } from "fflate";
import { describe, expect, it } from "vitest";
import { openDocx, saveDocxCopy } from "./docxPackage.js";
import { wordPageLayout, wordPaperStyle } from "./wordPageLayout.js";
import { wordFormatting } from "./wordFormatting.js";
import { wordTextBoxStyle } from "./wordTextBoxes.js";

const fixture = new Uint8Array(readFileSync("qa-ui-auto-tests/fixtures/taoffice/planning-textboxes.docx"));
const documentPart = "word/document.xml";
const headerPart = "word/header1.xml";

describe("Word drawing text boxes", () => {
  it("pairs an anchored textbox with its legacy fallback and retains the source geometry", () => {
    const source = openDocx(fixture);
    const [box, untouched] = source.textBoxes.get(documentPart);
    expect(box.paragraphs[0].text).toBe("Body textbox note");
    expect(box.fragments).toHaveLength(2);
    const text = "更新的正文备注 note";
    const output = saveDocxCopy(source, new Map([[box.paragraphs[0].id, text]]));
    const reopened = openDocx(output);
    const [edited, separate] = reopened.textBoxes.get(documentPart);
    expect(edited.paragraphs[0].text).toBe(text);
    expect(edited.fragments.map((paragraph) => paragraph.text)).toEqual([text, text]);
    expect(edited.geometry).toEqual(box.geometry);
    expect(separate.paragraphs).toMatchObject([{ text: untouched.paragraphs[0].text }]);
    expect(strFromU8(reopened.parts[documentPart]).match(/<w:b\/>/gu).length)
      .toBe(strFromU8(source.parts[documentPart]).match(/<w:b\/>/gu).length);
    for (const [name, bytes] of Object.entries(source.parts)) {
      if (name !== documentPart) expect(Buffer.from(reopened.parts[name]).equals(bytes)).toBe(true);
    }
  });

  it("edits a header textbox independently and projects the body boxes on their source page", () => {
    const source = openDocx(fixture);
    const { textBoxes, sections, pages } = wordPageLayout(source);
    expect(textBoxes.map((page) => page.map(({ paragraphs }) => paragraphs[0].text))).toEqual([
      ["Body textbox note", "Separate textbox note", "Header textbox note"], ["Header textbox note"],
    ]);
    expect(pages.flat().some(({ text }) => text?.includes("Body textbox note"))).toBe(false);
    const [header] = source.textBoxes.get(headerPart);
    const style = wordTextBoxStyle(header.geometry, wordPaperStyle(wordFormatting(source.xml), sections[0]));
    expect(style).toMatchObject({ left: "4.375in", width: 176 / 72 + "in" });
    const copied = openDocx(saveDocxCopy(source, new Map([[header.paragraphs[0].id, "Updated header note"]])));
    expect(copied.textBoxes.get(headerPart)[0].paragraphs[0].text).toBe("Updated header note");
    expect(Buffer.from(copied.parts[documentPart]).equals(source.parts[documentPart])).toBe(true);
  });
});
