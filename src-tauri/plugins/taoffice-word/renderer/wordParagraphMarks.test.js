import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { editWordParagraphMarks, openDocx, saveDocxCopy } from "./docxPackage.js";
import { wordFormatting } from "./wordFormatting.js";
import {
  patchWordParagraphMarks, wordMarkedRuns, wordParagraphStyleId, wordSelectedMark, wordStyleCatalog,
} from "./wordParagraphMarks.js";

const bytes = readFileSync("qa-ui-auto-tests/fixtures/taoffice/planning-notes.docx");
const ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

describe("Word paragraph formatting", () => {
  it("formats a mixed run selection and preserves the other formatting and package parts", () => {
    const docx = openDocx(bytes);
    const paragraph = docx.paragraphs.find((entry) => entry.text.startsWith("Owner approval"));
    const index = paragraph.index;
    const model = wordFormatting(docx.xml);
    const catalog = wordStyleCatalog(docx.parts["word/styles.xml"], model);
    const range = { index, start: 15, end: 22 };
    expect(wordSelectedMark(docx, model, catalog, new Map(), range, "bold")).toBe("mixed");
    const edits = editWordParagraphMarks(docx, new Map(), { ...range, mark: "bold", enabled: true });
    const reopened = openDocx(saveDocxCopy(docx, edits));
    const updated = wordFormatting(reopened.xml);
    const updatedParagraph = reopened.paragraphs.find((item) => item.index === index);
    const runs = wordMarkedRuns(updated, catalog, updatedParagraph, paragraph.text);
    expect(runs.map(({ text, marks }) => [text, marks.bold, marks.italic])).toEqual([
      ["Owner approval ", false, true], ["is ", true, true], ["requ", true, true], ["ired.", true, true],
    ]);
    expect(wordSelectedMark(reopened, updated, catalog, new Map(), range, "bold")).toBe(true);
    for (const [name, content] of Object.entries(docx.parts)) {
      if (name !== "word/document.xml") expect(reopened.parts[name]).toEqual(content);
    }
  });

  it("keeps pending text edits when changing a paragraph style, then writes new text to the same run", () => {
    const docx = openDocx(bytes);
    const paragraph = docx.paragraphs[1];
    const pending = new Map([[paragraph.id, "新标题"]]);
    const edits = editWordParagraphMarks(docx, pending, { index: paragraph.index, styleId: "Heading2" });
    const reopened = openDocx(saveDocxCopy(docx, edits));
    const model = wordFormatting(reopened.xml);
    const catalog = wordStyleCatalog(reopened.parts["word/styles.xml"], model);
    expect(wordParagraphStyleId(model, catalog, paragraph.index)).toBe("Heading2");
    expect(reopened.paragraphs[1].text).toBe("新标题");
    expect(wordParagraphStyleId(model, catalog, docx.paragraphs[0].index)).toBe("Heading1");
  });

  it("resolves styles and theme fonts, then applies family and size to only the selected run text", () => {
    const docx = openDocx(bytes);
    const paragraph = docx.paragraphs[2];
    const range = { index: paragraph.index, start: 0, end: 5 };
    const model = wordFormatting(docx.xml);
    const catalog = wordStyleCatalog(docx.parts["word/styles.xml"], model, docx.parts);
    expect(wordMarkedRuns(model, catalog, docx.paragraphs[0], docx.paragraphs[0].text)[0].marks)
      .toMatchObject({ fontFamily: "Calibri", fontSizePt: 14, color: "#365F91", bold: true });
    expect(wordSelectedMark(docx, model, catalog, new Map(), range, "fontFamily")).toBe("Cambria");
    expect(wordSelectedMark(docx, model, catalog, new Map(), range, "fontSizePt")).toBe(11);

    const edited = (previous, mark, value) => openDocx(saveDocxCopy(previous,
      editWordParagraphMarks(previous, new Map(), { ...range, mark, value })));
    const updated = edited(edited(docx, "fontFamily", "Microsoft YaHei"), "fontSizePt", 18.5);
    const updatedModel = wordFormatting(updated.xml);
    const runs = wordMarkedRuns(updatedModel, catalog, updated.paragraphs[2], paragraph.text);
    expect(runs.map(({ text, marks: { fontFamily, fontSizePt, bold, italic } }) =>
      [text, fontFamily, fontSizePt, bold, italic])).toEqual([
      ["Owner", "Microsoft YaHei", 18.5, false, true],
      [" approval is ", "Cambria", 11, false, true],
      ["required.", "Cambria", 11, true, true],
    ]);
    expect(updated.xml).toContain('w:eastAsia="Microsoft YaHei"');
    expect(updated.xml).toContain('<w:szCs w:val="37"');
    expect(wordSelectedMark(updated, updatedModel, catalog, new Map(), { ...range, end: 8 }, "fontSizePt")).toBe("mixed");
    expect(updated.parts["word/styles.xml"]).toEqual(docx.parts["word/styles.xml"]);
  });

  it("protects surrogate pairs and preserves comment boundaries when toggling a selected run", () => {
    const source = `<w:document xmlns:w="${ns}"><w:body><w:p>` +
      '<w:commentRangeStart w:id="1"/><w:r><w:t>👋 Hi</w:t></w:r><w:commentRangeEnd w:id="1"/>' +
      '<w:r><w:commentReference w:id="1"/></w:r></w:p></w:body></w:document>';
    expect(patchWordParagraphMarks(source, { index: 0, start: 1, end: 2, mark: "underline", enabled: true })).toBeNull();
    const changed = patchWordParagraphMarks(source, { index: 0, start: 0, end: 2, mark: "underline", enabled: true });
    expect(changed).toContain('w:commentRangeStart w:id="1"');
    expect(changed).toContain('w:commentRangeEnd w:id="1"');
    expect(changed).toContain('w:commentReference w:id="1"');
    expect(changed).toContain('<w:u w:val="single"');
    expect(changed).toContain('xml:space="preserve"> Hi');
  });

  it("applies strikethrough and font color, clears theme attributes, and resets to auto cleanly", () => {
    const docx = openDocx(bytes);
    const paragraph = docx.paragraphs[2];
    const range = { index: paragraph.index, start: 0, end: 5 };
    const edited = (previous, operation) => openDocx(saveDocxCopy(previous,
      editWordParagraphMarks(previous, new Map(), { ...range, ...operation })));
    const reopened = edited(edited(docx, { mark: "strike", enabled: true }), { mark: "color", value: "#d9363e" });
    const model = wordFormatting(reopened.xml);
    const catalog = wordStyleCatalog(reopened.parts["word/styles.xml"], model, reopened.parts);
    const runs = wordMarkedRuns(model, catalog, reopened.paragraphs[2], paragraph.text);
    expect(runs[0].marks).toMatchObject({ strike: true, color: "#D9363E" });
    expect(runs[1].marks.strike).toBe(false);
    expect(runs[1].marks.color).toBeUndefined();
    expect(reopened.xml).toContain('<w:strike w:val="1"');
    expect(reopened.xml).toContain('<w:color w:val="D9363E"');
    expect(reopened.xml.indexOf("<w:strike")).toBeLessThan(reopened.xml.indexOf("<w:color"));

    const themed = `<w:document xmlns:w="${ns}"><w:body><w:p><w:r>` +
      '<w:rPr><w:color w:val="4472C4" w:themeColor="accent1" w:themeTint="BF"/></w:rPr>' +
      '<w:t>Reset</w:t></w:r></w:p></w:body></w:document>';
    const reset = patchWordParagraphMarks(themed, { index: 0, start: 0, end: 5, mark: "color", value: "auto" });
    expect(reset).toContain('<w:color w:val="auto"');
    expect(reset).not.toContain("w:themeColor");
    expect(reset).not.toContain("w:themeTint");
  });
});
