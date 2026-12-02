// @vitest-environment node
import { describe, expect, it } from "vitest";
import { PDFDocument, PDFName, degrees } from "@cantoo/pdf-lib";
import { changePageLayout, detachPages, NO_DETACHED_PAGES, originalPages, sameLayout } from "./pdfEditorState.js";
import { savePdfPageEdits } from "./pdfPageEdits.js";

async function fixture() {
  const pdf = await PDFDocument.create();
  const first = pdf.addPage([240, 320]);
  const second = pdf.addPage([440, 210]);
  const third = pdf.addPage([520, 340]);
  third.setRotation(degrees(90));
  const form = pdf.getForm();
  const shared = form.createTextField("Reviewer");
  shared.setText("Ada");
  shared.addToPage(second);
  shared.addToPage(third);
  form.createCheckBox("Removed").addToPage(second);
  first.drawText("Introduction");
  return pdf.save();
}

describe("PDF page editing", () => {
  it("reorders and removes pages while preserving page identities, surviving widgets and annotations", async () => {
    const source = await fixture();
    const points = [[20, 30], [60, 70]];
    const marks = new Map([[3, [
      { kind: "highlight", points }, { kind: "box", points }, { kind: "ink", points },
      { kind: "note", points: [[8, 19]], text: "原文 − verified" },
    ]]]);
    const copy = await savePdfPageEdits(source, [{ number: 3, rotation: 90 }, { number: 1, rotation: 0 }], marks);
    const result = await PDFDocument.load(copy);
    const [third, first] = result.getPages();
    expect(result.getPageCount()).toBe(2);
    expect(third.getSize()).toEqual({ width: 520, height: 340 });
    expect(third.getRotation().angle).toBe(180);
    expect(first.getSize()).toEqual({ width: 240, height: 320 });
    const form = result.getForm();
    expect(form.getFields().map((field) => field.getName())).toEqual(["Reviewer"]);
    const reviewer = form.getTextField("Reviewer");
    expect(reviewer.getText()).toBe("Ada");
    expect(reviewer.acroField.getWidgets().map((widget) => widget.P())).toEqual([third.ref]);
    const annotations = third.node.Annots().asArray().map((ref) => result.context.lookup(ref));
    expect(annotations.map((item) => item.get(PDFName.of("Subtype")).toString())).toEqual([
      "/Widget", "/Highlight", "/Square", "/Ink", "/Text",
    ]);
    for (const item of annotations.slice(1)) {
      expect(item.get(PDFName.of("P"))).toEqual(third.ref);
      expect(item.lookup(PDFName.of("AP")).lookup(PDFName.of("N")).getContents().length).toBeGreaterThan(0);
    }
    expect(annotations.at(-1).get(PDFName.of("Contents")).decodeText()).toBe("原文 − verified");
    const original = await PDFDocument.load(source);
    expect(original.getPageCount()).toBe(3);
    expect(original.getPage(2).getRotation().angle).toBe(90);
    expect(original.getForm().getTextField("Reviewer").acroField.getWidgets()).toHaveLength(2);
  });

  it("rejects empty and ambiguous layouts and prevents saving a restricted document", async () => {
    const source = await fixture();
    await expect(savePdfPageEdits(source, [], new Map())).rejects.toThrow("layout");
    await expect(savePdfPageEdits(source, [originalPages(1)[0], originalPages(1)[0]], new Map())).rejects.toThrow("layout");
    const restricted = await PDFDocument.load(source);
    restricted.catalog.set(PDFName.of("Perms"), restricted.context.obj({}));
    await expect(savePdfPageEdits(await restricted.save(), originalPages(3), new Map())).rejects.toThrow("does not support");
  });

  it("exports separate text markup quads, portable appearances and the chosen highlight color", async () => {
    const layout = originalPages(3);
    const quads = [[22, 80, 56, 80, 22, 68, 56, 68], [36, 60, 92, 60, 36, 48, 92, 48]];
    const marks = new Map([[1, [
      { kind: "highlight", quads, color: "#B9FBC0" },
      { kind: "underline", quads },
      { kind: "strikeout", quads },
    ]]]);
    const pdf = await PDFDocument.load(await savePdfPageEdits(await fixture(), layout, marks));
    const annotations = pdf.getPage(0).node.Annots().asArray().map((ref) => pdf.context.lookup(ref));
    expect(annotations.map((annot) => annot.get(PDFName.of("Subtype")).toString()))
      .toEqual(["/Highlight", "/Underline", "/StrikeOut"]);
    for (const annotation of annotations) {
      expect(annotation.lookup(PDFName.of("QuadPoints")).asArray().map((value) => value.asNumber()))
        .toEqual(quads.flat());
      expect(annotation.lookup(PDFName.of("AP")).lookup(PDFName.of("N")).getContents().length).toBeGreaterThan(0);
    }
    expect(annotations[0].lookup(PDFName.of("C")).asArray().map((value) => value.asNumber()))
      .toEqual([185 / 255, 251 / 255, 192 / 255]);
  });

  it("exports an independent partition with its form widget and drops orphaned page streams", async () => {
    const original = await PDFDocument.load(await fixture());
    const removedStream = original.getPage(0).node.Contents().get(0);
    const exported = await savePdfPageEdits(await original.save(),
      [{ number: 3, rotation: 90 }], new Map(), { standalone: true });
    const result = await PDFDocument.load(exported);
    expect(result.getPageCount()).toBe(1);
    expect(result.getPage(0).getRotation().angle).toBe(180);
    const reviewer = result.getForm().getTextField("Reviewer");
    expect(reviewer.getText()).toBe("Ada");
    expect(reviewer.acroField.getWidgets().map((widget) => widget.P())).toEqual([result.getPage(0).ref]);
    expect(result.context.lookup(removedStream)).toBeUndefined();
  });

  it("splits before the selected page in visual order and keeps detached page identities", () => {
    const [first, second, third] = originalPages(3);
    const layout = [second, third, first];
    expect(detachPages(layout, NO_DETACHED_PAGES, 2, "split")).toBeNull();
    const { part, remaining, detached } = detachPages(layout, NO_DETACHED_PAGES, 3, "split");
    expect({ part, remaining }).toEqual({ part: [third, first], remaining: [second] });
    expect([...remaining, ...detached.removed, ...detached.split]).toEqual(layout);
    expect(detachPages(remaining, detached, 2, "extract")).toBeNull();
  });

  it("keeps the last page and reports the original layout after reversing a move or four rotations", () => {
    const initial = originalPages(2);
    let draft = changePageLayout(initial, 1, "later");
    expect(draft.map((page) => page.number)).toEqual([2, 1]);
    draft = changePageLayout(draft, 1, "earlier");
    for (let count = 0; count < 4; count++) draft = changePageLayout(draft, 2, "rotate");
    expect(sameLayout(draft, initial)).toBe(true);
    const single = detachPages(draft, NO_DETACHED_PAGES, 2, "remove");
    expect(detachPages(single.remaining, single.detached, 1, "remove")).toBeNull();
  });
});
