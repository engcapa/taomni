import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { editWordComment, editWordStructure, openDocx, saveDocxCopy, WORD_BODY_STRUCTURE, WORD_REVIEW_PARTS,
  wordDocumentForStructure } from "./docxPackage.js";
import { readWordComments } from "./wordComments.js";
import { wordFormatting } from "./wordFormatting.js";

const original = readFileSync("qa-ui-auto-tests/fixtures/taoffice/planning-notes.docx");
const readText = (bytes) => new TextDecoder().decode(bytes);
const comment = { index: 2, start: 0, end: 5, selectedText: "Owner", text: "复核条款\nConfirm & approve",
  author: "Review lead", date: "2026-11-30T08:00:00.000Z" };

function draftDocument(source, edits) {
  return wordDocumentForStructure(source, edits.get(WORD_BODY_STRUCTURE), edits.get(WORD_REVIEW_PARTS));
}

describe("Word comments", () => {
  it("retains the selected run and writes the comments XML, relationship and content type", () => {
    const source = openDocx(original);
    const selected = editWordComment(source, new Map(), { ...comment, end: 11, selectedText: "Owner appro" });
    const draft = draftDocument(source, selected.edits);
    const reopened = openDocx(saveDocxCopy(source, selected.edits));
    const result = { id: "0", text: comment.text, author: comment.author, anchor: { index: 2, start: 0, end: 11 } };
    expect(readWordComments(draft).items).toEqual([result]);
    expect(readWordComments(reopened).items).toEqual([result]);
    expect(reopened.paragraphs.find(({ index }) => index === 2).text).toBe("Owner approval is required.");
    const model = wordFormatting(reopened.xml);
    const markers = [...model.nodes[2].getElementsByTagNameNS(model.ns, "commentReference")];
    expect(markers.map((marker) => model.attr(marker, "id"))).toEqual(["0"]);
    expect(readText(reopened.parts["word/_rels/document.xml.rels"])).toContain('Target="comments.xml"');
    expect(readText(reopened.parts["[Content_Types].xml"])).toContain('PartName="/word/comments.xml"');
    expect(readText(reopened.parts["word/comments.xml"])).toContain("Confirm &amp; approve");
    const changed = new Set(["word/document.xml", "word/_rels/document.xml.rels", "[Content_Types].xml"]);
    for (const [name, bytes] of Object.entries(source.parts)) {
      if (!changed.has(name)) expect(reopened.parts[name]).toEqual(bytes);
    }
    expect(saveDocxCopy(source, new Map())).toBe(original);
  });

  it("preserves earlier comments when appending comments or editing another paragraph's structure", () => {
    const source = openDocx(original);
    const first = editWordComment(source, new Map(), comment);
    const current = draftDocument(source, first.edits);
    expect(editWordComment(current, first.edits, { ...comment, selectedText: "stale" })).toBeNull();
    const second = editWordComment(current, first.edits, { ...comment, text: "Second comment" });
    const updated = draftDocument(source, second.edits);
    const split = editWordStructure(updated, second.edits, { kind: "split", index: 1, start: 4, end: 4 });
    const reopened = openDocx(saveDocxCopy(source, split.edits));
    expect(readWordComments(reopened).items).toEqual([
      { id: "0", text: comment.text, author: comment.author, anchor: { index: 3, start: 0, end: 5 } },
      { id: "1", text: "Second comment", author: comment.author, anchor: { index: 3, start: 0, end: 5 } },
    ]);
  });
});
