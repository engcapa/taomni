import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { openDocx, saveDocxCopy } from "./docxPackage.js";
import { alignmentKey, indentKey, orientationKey, paragraphFormatting, patchWordFormatting, sectionPaper, spacingKey, wordFormatting } from "./wordFormatting.js";
import { wordParagraphAlignment, wordStyleCatalog } from "./wordParagraphMarks.js";
import { editableParagraphs } from "./wordXml.js";
import { wordPageLayout, wordParagraphStyle } from "./wordPageLayout.js";

function layout(body) {
  const xml = '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>'
    + body + "</w:body></w:document>";
  return wordPageLayout({ xml, paragraphs: editableParagraphs(xml) });
}

describe("Word editing page", () => {
  it("places repeated text in its own body paragraph or merged cell and preserves read-only fields", () => {
    const plain = "<w:p><w:r><w:t>Later</w:t></w:r></w:p>";
    const { pages: [[title, field, table, last]], paper } = layout(
      '<w:p><w:pPr><w:pStyle w:val="Title"/><w:jc w:val="center"/></w:pPr><w:r><w:t>Review</w:t></w:r></w:p>'
      + '<w:p><w:r><w:fldChar w:fldCharType="begin"/><w:t>Field result</w:t></w:r></w:p>'
      + '<w:tbl><w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr>' + plain
      + "</w:tc></w:tr></w:tbl>" + plain + '<w:sectPr><w:pgSz w:w="15840" w:h="12240"/>'
      + '<w:pgMar w:left="720" w:right="1440" w:top="0"/></w:sectPr>');
    expect(paper).toMatchObject({ width: "11in", minHeight: "8.5in", paddingLeft: "0.5in", paddingTop: "0in" });
    expect(title).toMatchObject({ heading: true, align: "center", paragraph: { id: 0 } });
    expect(field.text).toBe("Field result");
    expect(field.paragraph).toBeUndefined();
    expect(table.rows[0][0]).toMatchObject({ span: 2, blocks: [{ paragraph: { id: 1, tableDepth: 1 } }] });
    expect(last).toMatchObject({ paragraph: { id: 2, tableDepth: 0 } });
  });
  it("respects manual breaks in a paragraph and page-break-before without duplicating editable text", () => {
    const { pages } = layout('<w:p><w:r><w:t>End</w:t><w:br w:type="page"/><w:t>Start</w:t></w:r></w:p>'
      + '<w:p><w:pPr><w:pageBreakBefore/></w:pPr><w:r><w:t>Last</w:t></w:r></w:p>'
      + '<w:p><w:pPr><w:pageBreakBefore w:val="0"/></w:pPr><w:r><w:t>Tail</w:t></w:r></w:p>');
    expect(pages.map(page => page.map(p => p.text))).toEqual([["End"], ["Start"], ["Last", "Tail"]]);
    expect(pages[1][0].paragraph).toBeUndefined();
    expect(pages[2][0].paragraph.id).toBe(0);
  });

  it("changes a section's orientation and a single paragraph's spacing and indentation", () => {
    const bytes = new Uint8Array(readFileSync("qa-ui-auto-tests/fixtures/taoffice/planning-notes.docx"));
    const document = openDocx(bytes);
    const paragraph = document.paragraphs[1];
    const updated = openDocx(saveDocxCopy(document, new Map([
      [orientationKey(0), "landscape"], [spacingKey(paragraph.index), "360"], [indentKey(paragraph.index), "360"],
      [paragraph.id, "Updated body"],
    ])));
    const model = wordFormatting(updated.xml);
    expect(sectionPaper(model, 0)).toMatchObject({ base: "landscape", width: 15840, height: 12240 });
    expect(paragraphFormatting(model, paragraph.index)).toMatchObject({ line: 360, indent: 360 });
    expect(updated.paragraphs[1].text).toBe("Updated body");
    expect(paragraphFormatting(model, document.paragraphs[2].index)).toMatchObject({ line: null, indent: 0 });
    for (const [name, content] of Object.entries(document.parts)) {
      if (name !== "word/document.xml") expect(updated.parts[name], name).toEqual(content);
    }
  });

  it("targets only the section containing the selected paragraph", () => {
    const xml = '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>'
      + '<w:p><w:pPr><w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:pPr><w:r><w:t>First</w:t></w:r></w:p>'
      + '<w:p><w:r><w:t>Second</w:t></w:r></w:p><w:sectPr><w:pgSz w:w="12240" w:h="15840"/></w:sectPr>'
      + "</w:body></w:document>";
    const paragraphs = editableParagraphs(xml);
    const model = wordFormatting(xml);
    expect(wordPageLayout({ xml, paragraphs }, model).sections).toEqual([0, 1]);
    const section = paragraphFormatting(model, paragraphs[1].index).section;
    const changed = wordFormatting(patchWordFormatting(xml, new Map([[orientationKey(section), "landscape"]]), paragraphs));
    expect(sectionPaper(changed, 0)).toMatchObject({ base: "portrait", width: 11906, height: 16838 });
    expect(sectionPaper(changed, 1)).toMatchObject({ base: "landscape", width: 15840, height: 12240 });
  });

  it("keeps a continuous section on the same paper unless its dimensions change", () => {
    const file = readFileSync("qa-ui-auto-tests/fixtures/taoffice/planning-sections.docx");
    const document = openDocx(file);
    const model = wordFormatting(document.xml);
    const original = wordPageLayout(document, model);
    expect(original.sections).toEqual([0]);
    expect(original.pages[0].map((block) => block.section)).toEqual([0, 0, 0, 1, 1, 1]);

    const edits = new Map([[orientationKey(1), "landscape"]]);
    const draft = wordPageLayout(document, model, edits);
    expect(draft.sections).toEqual([0, 1]);
    expect(draft.sectionStyles[0]).toMatchObject({ width: "7in", minHeight: "8in", orientation: "portrait" });
    expect(draft.sectionStyles[1]).toMatchObject({ width: "8in", minHeight: "7in", orientation: "landscape" });
    expect(draft.pages[1].at(-1)).toMatchObject({ kind: "table", section: 1 });

    const saved = openDocx(saveDocxCopy(document, edits));
    const savedModel = wordFormatting(saved.xml);
    expect(wordPageLayout(saved, savedModel).pages.map((page) => page.map((block) => block.text)))
      .toEqual(draft.pages.map((page) => page.map((block) => block.text)));
    expect(sectionPaper(savedModel, 1)).toMatchObject({ base: "landscape", startType: "continuous" });
    expect(sectionPaper(savedModel, 0)).toMatchObject({ base: "portrait", width: 10080, height: 11520 });
    expect(saved.decorations.sections.map(({ headerRefs }) => headerRefs.find(({ type }) => type === "default")?.path))
      .toEqual(["word/header1.xml", "word/header1.xml"]);
    expect(saved.parts["word/header1.xml"]).toEqual(document.parts["word/header1.xml"]);
  });

  it("starts a new page at an incoming default section even when the preceding section was continuous", () => {
    const { pages } = layout('<w:p><w:pPr><w:sectPr><w:type w:val="continuous"/></w:sectPr></w:pPr>'
      + '<w:r><w:t>First</w:t></w:r></w:p><w:p><w:r><w:t>Second</w:t></w:r></w:p><w:sectPr/>');
    expect(pages.map((page) => page.map((block) => block.text))).toEqual([["First"], ["Second"]]);
  });

  it("resolves alignment from a styled paragraph and writes the chosen alignment to the selected cell only", () => {
    const ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    const styles = new TextEncoder().encode(`<w:styles xmlns:w="${ns}">
      <w:style w:type="paragraph" w:styleId="Centered"><w:pPr><w:jc w:val="center"/></w:pPr></w:style>
      <w:style w:type="paragraph" w:styleId="Child"><w:basedOn w:val="Centered"/></w:style>
      </w:styles>`);
    const xml = `<w:document xmlns:w="${ns}"><w:body>
      <w:p><w:pPr><w:pStyle w:val="Child"/></w:pPr><w:r><w:t>Body paragraph</w:t></w:r></w:p>
      <w:tbl><w:tr><w:tc><w:p><w:pPr><w:pStyle w:val="Child"/>
      <w:rPr><w:sz w:val="30"/></w:rPr></w:pPr><w:r><w:t>Table cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
      </w:body></w:document>`;
    const model = wordFormatting(xml);
    const catalog = wordStyleCatalog(styles, model);
    expect(wordParagraphAlignment(model, catalog, 0)).toBe("center");
    expect(wordParagraphAlignment(model, catalog, 1)).toBe("center");
    const paragraphs = editableParagraphs(xml);
    const { pages: [[, table]], formatting } = wordPageLayout({ xml, paragraphs }, model);
    const edits = new Map([[alignmentKey(1), "both"]]);
    expect(wordParagraphStyle(table.rows[0][0].blocks[0], formatting, edits, "center").textAlign).toBe("justify");
    const updated = wordFormatting(patchWordFormatting(xml, edits, paragraphs));
    expect(wordParagraphAlignment(updated, catalog, 0)).toBe("center");
    expect(wordParagraphAlignment(updated, catalog, 1)).toBe("both");
    const properties = updated.child(updated.nodes[1], "pPr");
    expect(updated.children(properties).map((node) => node.localName)).toEqual(["pStyle", "jc", "rPr"]);
  });
});

it("reopens the Microsoft cost table with its column widths, merged totals and band shading", () => {
  const bytes = new Uint8Array(readFileSync("qa-ui-auto-tests/fixtures/taoffice/project-costs.docx"));
  const docx = openDocx(bytes);
  const vision = docx.paragraphs.find(paragraph => paragraph.text === "Visión");
  const reopened = openDocx(saveDocxCopy(docx, new Map([[vision.id, "Visión 2026"]])));
  const [table] = wordPageLayout(reopened).pages[0];
  expect(table.width).toBe("5.5in");
  expect(parseFloat(table.columns[1]) / parseFloat(table.columns[0])).toBeCloseTo(2880 / 1260);
  expect(table.rows[1][0].blocks[0].paragraph.text).toBe("Visión 2026");
  expect(table.rows.at(-1).some(cell => cell.span > 1)).toBe(true);
  expect(table.rows[0][0].style).toMatchObject({ backgroundColor: "#FCDBDB", borderTop: "0.5pt solid #F79595" });
  expect(table.rows[1][1].style.backgroundColor).toBeUndefined();
});
