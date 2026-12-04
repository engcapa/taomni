import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import {
  editWordStructure, openDocx, saveDocxCopy, WORD_BODY_STRUCTURE, wordDocumentForStructure,
} from "./docxPackage.js";
import { spacingKey, wordFormatting } from "./wordFormatting.js";
import { changeWordParagraph } from "./wordParagraphStructure.js";
import { editableParagraphs } from "./wordXml.js";

const ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const originalBytes = readFileSync("qa-ui-auto-tests/fixtures/taoffice/planning-notes.docx");
const wrap = (body) => `<w:document xmlns:w="${ns}" xmlns:w14="urn:word14"><w:body>${body}</w:body></w:document>`;

describe("Word paragraph structure", () => {
  it("keeps all five original drawings when splitting after the pictures, including after a save", () => {
    const file = openDocx(readFileSync("qa-ui-auto-tests/fixtures/taoffice/VariousPictures.docx"));
    const result = editWordStructure(file, new Map(), { kind: "split", index: 5, start: 1, end: 1 });
    const reopened = openDocx(saveDocxCopy(file, result.edits));
    const model = wordFormatting(reopened.xml);
    const original = wordFormatting(file.xml);
    const drawings = (p) => Array.from(p.getElementsByTagNameNS(ns, "drawing"));
    expect(drawings(model.nodes[5])).toHaveLength(5);
    // Serializing a detached paragraph can move an inherited xmlns declaration onto a drawing.
    function drawingTree(node) {
      const attributes = Array.from(node.attributes)
        .filter(attr => attr.namespaceURI !== "http://www.w3.org/2000/xmlns/")
        .map(attr => [attr.namespaceURI, attr.localName, attr.value]).sort();
      return [node.namespaceURI, node.localName, attributes,
        Array.from(node.childNodes, child => child.nodeType === 1 ? drawingTree(child) : child.nodeValue)];
    }
    expect(drawings(model.nodes[5]).map(drawingTree)).toEqual(drawings(original.nodes[5]).map(drawingTree));
    expect(drawings(model.nodes[6])).toHaveLength(0);
    for (const [part, bytes] of Object.entries(file.parts)) {
      if (part !== "word/document.xml") expect(reopened.parts[part]).toEqual(bytes);
    }
  });

  it("splits an empty paragraph without a run and preserves its paragraph properties", () => {
    const source = wrap('<w:p><w:pPr><w:jc w:val="right"/></w:pPr></w:p>');
    const result = changeWordParagraph(source, { kind: "split", index: 0, start: 0, end: 0 });
    expect(editableParagraphs(result.xml).map(({ text }) => text)).toEqual(["", ""]);
    expect(wordFormatting(result.xml).root.getElementsByTagNameNS(ns, "jc")).toHaveLength(2);
  });

  it("splits the selected text across mixed runs without duplicating paragraph identities", () => {
    const unmodified = "<w:p> <w:r><w:t>Keep exact XML</w:t></w:r> </w:p>";
    const source = wrap('<w:p w14:paraId="11111111"><w:pPr><w:jc w:val="right"/></w:pPr>' +
      '<w:r><w:t>alpha &amp; </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>beta</w:t></w:r></w:p>' + unmodified);
    const split = changeWordParagraph(source, { kind: "split", index: 0, start: 6, end: 8 });
    expect(split.focus).toEqual({ index: 1, caret: 0 });
    expect(editableParagraphs(split.xml).map(({ text }) => text)).toEqual(["alpha ", "beta", "Keep exact XML"]);
    expect(split.xml).toContain(unmodified);
    const model = wordFormatting(split.xml);
    expect(model.nodes[1].getAttributeNS("urn:word14", "paraId")).toBeNull();
    expect(model.nodes[0].getAttributeNS("urn:word14", "paraId")).toBe("11111111");
    expect(model.nodes[1].getElementsByTagNameNS(ns, "b")).toHaveLength(1);
    expect(model.nodes[1].getElementsByTagNameNS(ns, "jc")).toHaveLength(1);
    const joined = changeWordParagraph(split.xml, { kind: "merge", index: 1 });
    expect(joined.focus).toEqual({ index: 0, caret: 6 });
    expect(editableParagraphs(joined.xml)[0].text).toBe("alpha beta");
    expect(wordFormatting(joined.xml).nodes[0].getElementsByTagNameNS(ns, "b")).toHaveLength(1);
  });

  it("keeps empty paragraphs editable and respects section and comment anchors", () => {
    const source = wrap('<w:p><w:r><w:t>👋 Word</w:t></w:r></w:p>' +
      '<w:p><w:pPr><w:sectPr/></w:pPr><w:r><w:t>Next section</w:t></w:r></w:p>' +
      '<w:p><w:commentRangeStart w:id="1"/><w:r><w:t>Commented text</w:t></w:r><w:commentRangeEnd w:id="1"/></w:p>');
    expect(changeWordParagraph(source, { kind: "split", index: 0, start: 1, end: 1 })).toBeNull();
    const split = changeWordParagraph(source, { kind: "split", index: 0, start: 0, end: 0 });
    expect(editableParagraphs(split.xml).slice(0, 2).map(({ text }) => text)).toEqual(["", "👋 Word"]);
    expect(changeWordParagraph(source, { kind: "merge", index: 1 })).toBeNull();
    expect(changeWordParagraph(source, { kind: "split", index: 2, start: 0, end: 0 })).toBeNull();
  });

  it("replaces consecutive paragraphs in one rewrite, retaining both end formats and pending edits", () => {
    const file = openDocx(originalBytes);
    const result = editWordStructure(file, new Map([[1, "New & plan"]]), {
      kind: "replaceRange", index: 1, endIndex: 2, start: 6, end: 6, text: "<ok>",
    });
    expect(result.focus).toEqual({ index: 1, caret: 10 });
    const saved = openDocx(saveDocxCopy(file, result.edits));
    expect(saved.paragraphs).toHaveLength(file.paragraphs.length - 1);
    expect(saved.paragraphs[1].text).toBe("New & <ok>approval is required.");
    const model = wordFormatting(saved.xml);
    const runs = model.children(model.nodes[1]).filter(node => node.localName === "r");
    expect(runs.map(run => run.textContent)).toEqual(["New & <ok>", "approval is ", "required."]);
    expect(model.child(model.child(runs[1], "rPr"), "i")).toBeTruthy();
    expect(model.child(model.child(runs[2], "rPr"), "b")).toBeTruthy();
  });

  it("only merges sibling text paragraphs in the same story and preserves anchored content", () => {
    const para = text => "<w:p><w:r><w:t>" + text + "</w:t></w:r></w:p>";
    const cell = text => "<w:tc>" + para(text) + "</w:tc>";
    const op = { kind: "replaceRange", index: 0, endIndex: 1, start: 1, end: 1, text: "" };
    const same = wrap("<w:tbl><w:tr><w:tc>" + para("AA") + para("BB") + "</w:tc></w:tr></w:tbl>");
    expect(editableParagraphs(changeWordParagraph(same, op).xml)[0].text).toBe("AB");
    expect(changeWordParagraph(wrap("<w:tbl><w:tr>" + cell("AA") + cell("BB") + "</w:tr></w:tbl>"), op)).toBeNull();
    for (const marker of ["<w:pPr><w:sectPr/></w:pPr>", '<w:commentRangeStart w:id="0"/>',
      "<w:r><w:drawing/></w:r>", '<w:ins w:id="0"><w:r><w:t>review</w:t></w:r></w:ins>']) {
      expect(changeWordParagraph(wrap(para("AA") + "<w:p>" + marker + "</w:p>" + para("BB")),
        { ...op, endIndex: 2 })).toBeNull();
    }
  });

  it("folds current text and layout into the body and writes later edits against the new paragraphs", () => {
    const document = openDocx(originalBytes);
    const edits = new Map([[1, "Approval & terms"], [spacingKey(1), "360"]]);
    const split = editWordStructure(document, edits, { kind: "split", index: 1, start: 9, end: 9 });
    const current = wordDocumentForStructure(document, split.edits.get(WORD_BODY_STRUCTURE));
    expect(current.paragraphs.slice(1, 3).map(({ text }) => text)).toEqual(["Approval ", "& terms"]);
    const later = new Map(split.edits).set(2, "已审阅条款");
    const reopened = openDocx(saveDocxCopy(document, later));
    expect(reopened.paragraphs.slice(1, 4).map(({ text }) => text)).toEqual(["Approval ", "已审阅条款", "Owner approval is required."]);
    expect(reopened.xml.match(/w:line="360"/g)).toHaveLength(2);
    for (const [name, part] of Object.entries(document.parts)) {
      if (name !== "word/document.xml") expect(Buffer.compare(reopened.parts[name], part)).toBe(0);
    }
    expect(saveDocxCopy(document, new Map())).toBe(originalBytes);
  });
});
