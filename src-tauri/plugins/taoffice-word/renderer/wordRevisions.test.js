import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { editWordComment, editWordRevision, openDocx, saveDocxCopy, WORD_BODY_STRUCTURE, WORD_REVIEW_PARTS,
  wordDocumentForStructure } from "./docxPackage.js";
import { readWordComments } from "./wordComments.js";
import { wordFormatting } from "./wordFormatting.js";
import { readWordRevisions, resolveWordRevision, trackWordRevision } from "./wordRevisions.js";
import { editableParagraphs } from "./wordXml.js";

const ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const wrap = (body) => `<w:document xmlns:w="${ns}"><w:body>${body}</w:body></w:document>`;
const author = "Review lead";
const date = "2026-11-30T08:00:00.000Z";

describe("Word tracked changes", () => {
  it("tracks replacements as independent insertion and deletion and restores formatted runs when rejecting deletion", () => {
    const rest = '<w:p w:rsidR="00FFAAFF"><w:r><w:t>Preserve this paragraph</w:t></w:r></w:p>';
    const xml = wrap('<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>First</w:t></w:r><w:r><w:t> draft</w:t></w:r></w:p>' + rest);
    const tracked = trackWordRevision(xml, { index: 0, start: 0, end: 11, selectedText: "First draft", text: "Final", author, date });
    expect(tracked.xml).toContain(rest);
    expect(tracked.xml).toContain('<w:delText xml:space="preserve"> draft</w:delText>');
    expect(editableParagraphs(tracked.xml)[0]).toMatchObject({ text: "Final", revisions: true });
    const [deletion, insertion] = readWordRevisions(tracked.xml);
    expect(deletion).toMatchObject({ kind: "del", text: "First draft", author, available: true });
    expect(insertion).toMatchObject({ kind: "ins", text: "Final", author, available: true });
    expect(insertion.id).not.toBe(deletion.id);
    const reject = resolveWordRevision(tracked.xml, { ...insertion, accept: false });
    const restore = resolveWordRevision(reject.xml, { ...deletion, accept: false });
    expect(readWordRevisions(restore.xml)).toEqual([]);
    expect(editableParagraphs(restore.xml)[0]).toMatchObject({ text: "First draft", revisions: false });
    expect(wordFormatting(restore.xml).nodes[0].getElementsByTagNameNS(ns, "b")).toHaveLength(1);
    expect(resolveWordRevision(restore.xml, { ...insertion, accept: true })).toBeNull();
  });

  it("accepts only the nominated revision and retains the comments and untouched DOCX package parts", () => {
    const source = openDocx(readFileSync("qa-ui-auto-tests/fixtures/taoffice/planning-notes.docx"));
    let edits = new Map();
    const current = () => wordDocumentForStructure(source, edits.get(WORD_BODY_STRUCTURE), edits.get(WORD_REVIEW_PARTS));
    edits = editWordComment(source, edits, { index: 2, start: 0, end: 5, selectedText: "Owner", text: "Confirm owner", author, date }).edits;
    const title = current().paragraphs[0].text;
    edits = editWordRevision(current(), edits, { index: 0, start: title.length, end: title.length, selectedText: "", text: " review", author, date }).edits;
    const paragraph = current().paragraphs[1].text;
    edits = editWordRevision(current(), edits, { index: 1, start: 0, end: 2, selectedText: paragraph.slice(0, 2), text: "", author, date }).edits;
    const [inserted, deleted] = readWordRevisions(current().xml);
    expect(deleted).toMatchObject({ kind: "del", text: paragraph.slice(0, 2) });
    edits = editWordRevision(current(), edits, { ...inserted, accept: true }).edits;
    const reopened = openDocx(saveDocxCopy(source, edits));
    expect(reopened.paragraphs[0]).toMatchObject({ text: title + " review", revisions: false });
    expect(reopened.paragraphs[1]).toMatchObject({ text: paragraph.slice(2), revisions: true });
    expect(readWordRevisions(reopened.xml)).toEqual([deleted]);
    expect(readWordComments(reopened).items[0]).toMatchObject({ text: "Confirm owner", anchor: { start: 0, end: 5 } });
    expect(reopened.parts["word/header1.xml"]).toEqual(source.parts["word/header1.xml"]);
    expect(reopened.parts["word/footer1.xml"]).toEqual(source.parts["word/footer1.xml"]);
  });
});
