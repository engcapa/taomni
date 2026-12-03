import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { unzipSync, zipSync } from "fflate";
import { describe, expect, it } from "vitest";
import { createPresentation } from "./createPresentation.js";
import { openPresentation, presentationPreviewBytes, savePresentationCopy } from "./presentationPackage.js";
import { moveSlide, SLIDE_ORDER_EDIT } from "./presentationOrder.js";
import { slideTransitionKey } from "./presentationTransitions.js";
import { changeSlideVisibility, slideHiddenKey } from "./presentationVisibility.js";
import { canvasTextBoxes } from "./presentationTextBoxes.js";
import { shapeFrameKey } from "./presentationTransforms.js";
import { availableSlideLayouts, currentSlideLayout, slideLayoutKey, slideLayouts } from "./presentationLayouts.js";
import { relationshipPart } from "./presentationOpc.js";
import { readSlideConnectors, slideConnectorKey } from "./presentationConnections.js";

const bytes = new Uint8Array(readFileSync(resolve("qa-ui-auto-tests/fixtures/taoffice/ppt-review.pptx")));
const decoder = new TextDecoder();
const encoder = new TextEncoder();

function xml(data) { return decoder.decode(data); }

it("persists hidden slides as the native show attribute and restores them", () => {
  const original = openPresentation(bytes);
  const slide = original.slides[1];
  const hiddenEdit = new Map([[slideHiddenKey(slide.path), true]]);
  const hidden = openPresentation(savePresentationCopy(original, hiddenEdit));
  expect(hidden.slides[1].hidden).toBe(true);
  expect(hidden.slides[1].xml).toMatch(/show="0"/u);
  expect(hidden.parts[original.slides[0].path]).toEqual(original.parts[original.slides[0].path]);
  const shown = openPresentation(savePresentationCopy(hidden,
    new Map([[slideHiddenKey(slide.path), false]])));
  expect(shown.slides[1].hidden).toBe(false);
  expect(shown.slides[1].xml).not.toMatch(/show="0"/u);
  expect(changeSlideVisibility(slide.xml, true)).toMatch(/show="0"/u);
});

it("persists hidden state on the relationship-ordered first slide after reordering", () => {
  const original = openPresentation(bytes);
  const reordered = moveSlide(original.slides, 0, 1);
  const first = reordered[0];
  const edits = new Map([
    [SLIDE_ORDER_EDIT, JSON.stringify(reordered.map(({ path }) => path))],
    [slideHiddenKey(first.path), true],
  ]);
  const saved = openPresentation(savePresentationCopy(original, edits));
  expect(saved.slides.map(({ path }) => path)).toEqual(reordered.map(({ path }) => path));
  expect(saved.slides[0].hidden).toBe(true);
  expect(saved.slides[1].hidden).toBe(false);
  expect(saved.slides[0].xml).toMatch(/show="0"/u);
  expect(saved.slides[1].xml).not.toMatch(/show="0"/u);
  expect(saved.parts[reordered[1].path]).toEqual(original.parts[reordered[1].path]);
});

describe("PPTX presentation packages", () => {
  it("saves an attached connector only in the selected slide and preserves both shape references", () => {
    const base = openPresentation(bytes);
    const slide = base.slides[0];
    const key = slideConnectorKey(slide.path);
    const change = new Map([[key, [{ start: "3", end: "4" }]]]);
    for (const saved of [savePresentationCopy(base, change), presentationPreviewBytes(base, change)]) {
      const reopened = openPresentation(saved);
      expect(readSlideConnectors(reopened.parts, slide.path)).toEqual([{ start: "3", end: "4" }]);
      const parser = new DOMParser();
      const source = parser.parseFromString(slide.xml, "application/xml").documentElement;
      const updated = parser.parseFromString(reopened.slides[0].xml, "application/xml").documentElement;
      const connector = updated.getElementsByTagNameNS(updated.namespaceURI, "cxnSp")[0];
      const properties = connector.getElementsByTagNameNS(updated.namespaceURI, "cNvPr")[0];
      const existingIds = Array.from(source.getElementsByTagNameNS(source.namespaceURI, "cNvPr"))
        .map((node) => node.getAttribute("id"));
      expect(properties.getAttribute("id")).toMatch(/^[1-9]\d*$/u);
      expect(existingIds).not.toContain(properties.getAttribute("id"));
      expect(connector.getElementsByTagNameNS("*", "stCxn")[0].getAttribute("idx")).toBe("1");
      expect(connector.getElementsByTagNameNS("*", "endCxn")[0].getAttribute("idx")).toBe("3");
      connector.remove();
      const serializer = new XMLSerializer();
      expect(serializer.serializeToString(updated)).toBe(serializer.serializeToString(source));
      for (const [part, content] of Object.entries(base.parts)) {
        if (part !== slide.path) expect(reopened.parts[part], part).toEqual(content);
      }
    }
    const invalid = new Map([[key, [{ start: "3", end: "4294967295" }]]]);
    expect(() => savePresentationCopy(base, invalid)).toThrow("Choose two different supported shapes");
  });

  it("applies a registered layout and remaps only the matching slide placeholder", () => {
    const input = readFileSync("qa-ui-auto-tests/fixtures/taoffice/ppt-master-layout.pptx");
    const original = openPresentation(input);
    const slide = original.slides[1];
    const slideRelations = relationshipPart(slide.path);
    const board = "ppt/slideLayouts/slideLayout2.xml";
    const noPlaceholders = "ppt/slideLayouts/slideLayout3.xml";
    const layouts = availableSlideLayouts(original.parts, slide.path, slideLayouts(original));
    expect(layouts).toContainEqual({ id: board, name: "Board report", type: null, compatible: true });
    expect(layouts.find(({ id }) => id === noPlaceholders)?.compatible).toBe(false);

    const edit = new Map([[slideLayoutKey(slide.path), board]]);
    const normalize = (xml) => new XMLSerializer().serializeToString(
      new DOMParser().parseFromString(xml, "application/xml").documentElement);
    for (const bytes of [savePresentationCopy(original, edit), presentationPreviewBytes(original, edit)]) {
      const changed = openPresentation(bytes);
      expect(currentSlideLayout(changed.parts, slide.path)).toBe(board);
      expect(normalize(changed.slides[1].xml))
        .toBe(normalize(slide.xml.replace('type="title" idx="1"', 'type="ctrTitle" idx="3"')));
      expect(changed.slides[1].visible).toEqual(slide.visible);
      expect(changed.slides[1].notes.text).toBe(slide.notes.text);
      for (const [part, bytes] of Object.entries(original.parts)) {
        if (part !== slide.path && part !== slideRelations) expect(changed.parts[part], part).toEqual(bytes);
      }
    }
    expect(() => savePresentationCopy(original, new Map([[slideLayoutKey(slide.path), noPlaceholders]])))
      .toThrow("incompatible with the slide placeholders");
    expect(() => savePresentationCopy(original, new Map([[slideLayoutKey(slide.path), "ppt/slideLayouts/missing.xml"]])))
      .toThrow("registered by a slide master");
  });

  it("moves and resizes a shape by changing only its DrawingML geometry", () => {
    const original = openPresentation(bytes);
    const slide = original.slides[0];
    const shape = canvasTextBoxes(original, slide).find(({ name }) => name === "Shape 2");
    expect(shape).toMatchObject({ move: true, resize: true, paragraphs: [] });
    const next = { ...shape.frame, x: shape.frame.x + 91440, width: shape.frame.width + 91440 };
    const key = shapeFrameKey(slide.path, shape.id);
    const changes = new Map([[key, next]]);
    const reopened = openPresentation(savePresentationCopy(original, changes));
    const restored = canvasTextBoxes(reopened, reopened.slides[0]).find(({ id }) => id === shape.id);
    expect(restored.frame).toEqual(next);
    const paragraphContents = ({ paragraphs }) => paragraphs.map(({ id, shapeId, text }) => ({ id, shapeId, text }));
    expect(paragraphContents(reopened.slides[0])).toEqual(paragraphContents(slide));
    for (const [name, content] of Object.entries(original.parts)) {
      if (name !== slide.path) expect(reopened.parts[name], name).toEqual(content);
    }
    const before = slide.xml.replace(/^<\?xml.*?\?>\s*/u, "");
    const after = reopened.slides[0].xml.replace(/^<\?xml.*?\?>\s*/u, "");
    const doc = new DOMParser();
    const shapeInAfter = doc.parseFromString(after, "application/xml").getElementsByTagNameNS("*", "sp")[2];
    shapeInAfter.getElementsByTagNameNS("*", "off")[0].setAttribute("x", String(shape.frame.x));
    shapeInAfter.getElementsByTagNameNS("*", "ext")[0].setAttribute("cx", String(shape.frame.width));
    expect(shapeInAfter.ownerDocument.documentElement.isEqualNode(doc.parseFromString(before, "application/xml").documentElement)).toBe(true);
    changes.set(key, { ...next, x: original.widthEmu });
    expect(() => savePresentationCopy(original, changes)).toThrow("cannot be moved");
  });

  it("saves the selected transition without changing sibling slides, timing, or advance settings", () => {
    const parts = unzipSync(bytes);
    const target = "ppt/slides/slide2.xml";
    const existing = '<p:transition spd="slow" advClick="0" advTm="1500"><p:fade/></p:transition>';
    const timing = '<p:timing><p:tnLst/></p:timing>';
    parts[target] = encoder.encode(xml(parts[target]).replace("</p:sld>", existing + timing + "</p:sld>"));
    const original = openPresentation(zipSync(parts));
    const key = slideTransitionKey(target);
    expect(original.slides[1].transition).toBe("fade");
    const edited = openPresentation(savePresentationCopy(original, new Map([[key, "push"]])));
    expect(edited.slides[1].transition).toBe("push");
    expect(edited.slides[1].xml).toBe(original.slides[1].xml.replace("<p:fade/>", '<p:push dir="l"/>'));
    for (const [part, source] of Object.entries(original.parts)) {
      if (part !== target) expect(edited.parts[part], part).toEqual(source);
    }
    const cleared = openPresentation(savePresentationCopy(edited, new Map([[key, "none"]])));
    expect(cleared.slides[1].transition).toBe("none");
    expect(cleared.slides[1].xml).toContain('<p:transition spd="slow" advClick="0" advTm="1500"></p:transition>' + timing);
  });

  it("adds a transition before slide timing and protects unrelated legacy effects", () => {
    const parts = unzipSync(bytes);
    const target = "ppt/slides/slide2.xml";
    const timing = '<p:timing><p:tnLst/></p:timing>';
    parts[target] = encoder.encode(xml(parts[target]).replace("</p:sld>", timing + "</p:sld>"));
    const key = slideTransitionKey(target);
    const original = openPresentation(zipSync(parts));
    const edited = openPresentation(savePresentationCopy(original, new Map([[key, "fade"]])));
    expect(edited.slides[1].xml).toContain("<p:transition><p:fade/></p:transition>" + timing);
    parts[target] = encoder.encode(edited.slides[1].xml.replace("<p:fade/>", "<p:checker/>"));
    const legacy = openPresentation(zipSync(parts));
    expect(legacy.slides[1].transition).toBe("other");
    expect(() => savePresentationCopy(legacy, new Map([[key, "fade"]]))).toThrow("unsupported features");
  });

  it("preserves presentation order from OPC relationships", () => {
    const parts = unzipSync(bytes);
    const name = "ppt/presentation.xml";
    const entries = xml(parts[name]).match(/<p:sldId\s[^>]*\/>/gu);
    expect(entries).toHaveLength(2);
    const [first, second] = entries;
    parts[name] = encoder.encode(xml(parts[name]).replace(first + second, second + first));
    const opened = openPresentation(zipSync(parts));
    expect(opened.slides.map((slide) => slide.visible[0])).toEqual(["Delivery appendix", "Quarterly review"]);
  });

  it("saves slide movement without changing the slide IDs, notes, or relationships", () => {
    const opened = openPresentation(bytes);
    const order = moveSlide(opened.slides, 0, 1);
    const edits = new Map([[SLIDE_ORDER_EDIT, JSON.stringify(order.map(({ path }) => path))]]);
    const reopened = openPresentation(savePresentationCopy(opened, edits));
    expect(reopened.slides.map(({ path, relationshipId }) => [path, relationshipId]))
      .toEqual(order.map(({ path, relationshipId }) => [path, relationshipId]));
    expect(reopened.slides.map((slide) => slide.notes.text)).toEqual(order.map((slide) => slide.notes.text));
    for (const [part, original] of Object.entries(opened.parts)) {
      if (part !== opened.file) expect(reopened.parts[part], part).toEqual(original);
    }
    edits.set(SLIDE_ORDER_EDIT, JSON.stringify([order[0].path, order[0].path]));
    expect(() => savePresentationCopy(opened, edits)).toThrow("slide order");
  });

  it("patches mixed-style runs and table-cell text without changing other package parts", () => {
    const opened = openPresentation(bytes);
    const changes = new Map();
    for (const paragraph of opened.slides[0].paragraphs) {
      if (paragraph.text === "Pilot moves with approval") changes.set(paragraph.id, "Pilot moves after legal & customer approval");
      if (paragraph.text === "Ready") changes.set(paragraph.id, " Ready <for launch> ");
    }
    expect(changes.size).toBe(2);
    const updated = savePresentationCopy(opened, changes);
    const reread = openPresentation(updated);
    expect(reread.slides[0].paragraphs.map((paragraph) => paragraph.text))
      .toEqual(expect.arrayContaining(["Pilot moves after legal & customer approval", " Ready <for launch> "]));
    const originalSlide = opened.slides[0].xml;
    const patchedSlide = reread.slides[0].xml;
    const runProperties = (slide) => slide.match(/<a:rPr[^>]*(?:\/>|>.*?<\/a:rPr>)/gus);
    expect(runProperties(patchedSlide)).toEqual(runProperties(originalSlide));
    expect(patchedSlide).toContain('xml:space="preserve"> Ready &lt;for launch&gt; ');
    expect(Object.keys(reread.parts).sort()).toEqual(Object.keys(opened.parts).sort());
    for (const [name, content] of Object.entries(opened.parts)) {
      if (name !== opened.slides[0].path) expect(Buffer.from(reread.parts[name]).equals(Buffer.from(content)), name).toBe(true);
    }
    expect(savePresentationCopy(opened, new Map())).toBe(bytes);
  });

  it("updates only the speaker-notes part and preserves the slide number and other notes", () => {
    const opened = openPresentation(bytes);
    const note = opened.slides[0].notes;
    expect(note).toMatchObject({ editable: true, text: "Preserve this original speaker note." });
    const text = "发言提纲\nReview A & B";
    const updated = openPresentation(savePresentationCopy(opened, new Map([[note.key, text]])));
    expect(updated.slides[0].notes.text).toBe(text);
    expect(xml(updated.parts[note.path])).toContain('type="slidenum"');
    expect(xml(updated.parts[note.path])).toContain("Review A &amp; B");
    for (const [part, original] of Object.entries(opened.parts)) {
      if (part !== note.path) expect(updated.parts[part], part).toEqual(original);
    }
  });

  it.each([true, false])("creates a notes slide with an existing master: %s", (keepMaster) => {
    const parts = unzipSync(bytes);
    const slideRels = "ppt/slides/_rels/slide1.xml.rels";
    const notePath = "ppt/notesSlides/notesSlide1.xml";
    const masterPath = "ppt/notesMasters/notesMaster1.xml";
    const removeOverride = (name) => {
      const path = "[Content_Types].xml";
      parts[path] = encoder.encode(xml(parts[path]).replace(/<Override [^>]+\/>/gu, (entry) =>
        entry.includes('PartName="/' + name + '"') ? "" : entry));
    };
    const removeRelationship = (path, type) => {
      parts[path] = encoder.encode(xml(parts[path]).replace(/<Relationship [^>]+\/>/gu, (entry) =>
        entry.includes("/" + type + '"') ? "" : entry));
    };
    removeRelationship(slideRels, "notesSlide");
    removeOverride(notePath);
    delete parts[notePath];
    delete parts["ppt/notesSlides/_rels/notesSlide1.xml.rels"];
    if (!keepMaster) {
      removeRelationship("ppt/slides/_rels/slide2.xml.rels", "notesSlide");
      removeRelationship("ppt/_rels/presentation.xml.rels", "notesMaster");
      removeOverride("ppt/notesSlides/notesSlide2.xml");
      removeOverride(masterPath);
      delete parts["ppt/notesSlides/notesSlide2.xml"];
      delete parts["ppt/notesSlides/_rels/notesSlide2.xml.rels"];
      delete parts[masterPath];
      delete parts["ppt/notesMasters/_rels/notesMaster1.xml.rels"];
      parts["ppt/presentation.xml"] = encoder.encode(xml(parts["ppt/presentation.xml"])
        .replace(/<p:notesMasterIdLst>.*?<\/p:notesMasterIdLst>/su, ""));
    }
    const opened = openPresentation(zipSync(parts));
    const note = opened.slides[0].notes;
    expect(note).toMatchObject({ editable: true, text: "" });
    const text = " First note \nSecond line";
    const updated = openPresentation(savePresentationCopy(opened, new Map([[note.key, text]])));
    expect(updated.slides[0].notes.text).toBe(text);
    expect(updated.notesMaster.path).toBe(masterPath);
    expect(xml(updated.parts[slideRels])).toContain('Target="/' + notePath + '"');
    const noteRels = xml(updated.parts["ppt/notesSlides/_rels/notesSlide1.xml.rels"]);
    expect(noteRels).toContain('Target="/' + masterPath + '"');
    expect(noteRels).toContain('Target="/ppt/slides/slide1.xml"');
    expect(xml(updated.parts["[Content_Types].xml"])).toContain('PartName="/' + notePath + '"');
    expect(updated.parts["ppt/slides/slide1.xml"]).toEqual(parts["ppt/slides/slide1.xml"]);
    if (keepMaster) expect(updated.parts[masterPath]).toEqual(parts[masterPath]);
    else expect(xml(updated.parts["ppt/notesMasters/_rels/notesMaster1.xml.rels"])).toContain('Target="/ppt/theme/theme1.xml"');
  });

  it("filters external and root-escaping preview relationships without removing them from the saved copy", () => {
    const original = unzipSync(bytes);
    const name = "ppt/slides/_rels/slide1.xml.rels";
    original[name] = encoder.encode(xml(original[name]).replace("</Relationships>", [
      '<Relationship Id="rIdExternal" Type="image" TargetMode="External" Target="https://example.invalid/ppt.png"/>',
      '<Relationship Id="rIdAbsolute" Type="image" Target="https://example.invalid/undocumented.png"/>',
      '<Relationship Id="rIdEscape" Type="image" Target="../../../other.png"/>',
      "</Relationships>",
    ].join("")));
    const opened = openPresentation(zipSync(original));
    const edited = new Map([[opened.slides[0].paragraphs[0].id, "Edited"]]);
    const preview = unzipSync(presentationPreviewBytes(opened, edited));
    expect(xml(preview[name])).not.toMatch(/rIdExternal|rIdAbsolute|rIdEscape/u);
    expect(xml(preview[name])).toContain("slideLayout1.xml");
    expect(xml(unzipSync(savePresentationCopy(opened, edited))[name])).toBe(xml(original[name]));
  });

  it("keeps signed presentations read-only and rejects invalid replacement text", () => {
    const original = unzipSync(bytes);
    original["_xmlsignatures/sig1.xml"] = encoder.encode("<Signature/>");
    const signed = openPresentation(zipSync(original));
    const paragraph = signed.slides[0].paragraphs[0];
    expect(signed.editable).toBe(false);
    expect(() => savePresentationCopy(signed, new Map([[paragraph.id, "Edited"]]))).toThrow("read-only");
    expect(() => savePresentationCopy(openPresentation(bytes), new Map([[paragraph.id, "invalid\nreplacement"]]))).toThrow("single line");
  });

  it("rejects path traversal and XML document types before providing preview bytes", () => {
    const parts = unzipSync(bytes);
    parts["../escaped.xml"] = encoder.encode("<test/>");
    expect(() => openPresentation(zipSync(parts))).toThrow();
    delete parts["../escaped.xml"];
    const slide = "ppt/slides/slide1.xml";
    parts[slide] = encoder.encode(xml(parts[slide]).replace("?>", '?><!DOCTYPE p:sld SYSTEM "https://example.invalid/ppt.dtd">'));
    expect(() => openPresentation(zipSync(parts))).toThrow("document type");
  });

  it("creates a standard 16:9 presentation with editable title and subtitle", async () => {
    const opened = openPresentation(await createPresentation("Launch update", "March readiness"));
    expect(opened.width / opened.height).toBeCloseTo(16 / 9);
    expect(opened.slides).toHaveLength(1);
    expect(opened.slides[0].paragraphs.map((paragraph) => paragraph.text)).toEqual(["Launch update", "March readiness"]);
  });
});
