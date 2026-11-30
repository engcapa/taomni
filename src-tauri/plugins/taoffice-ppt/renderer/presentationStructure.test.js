import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { strFromU8, strToU8, unzipSync, zipSync } from "fflate";
import { describe, expect, it } from "vitest";
import { openPresentation, savePresentationCopy } from "./presentationPackage.js";
import { checkedSlideStructure } from "./presentationStructure.js";
import { slideLayouts } from "./presentationLayouts.js";
import { editSlideStructure } from "./presentationStructureEngine.js";
import { canvasTextBoxes, checkedCanvasShapeInsertion } from "./presentationTextBoxes.js";
import { readSlideConnectors, slideConnectorKey } from "./presentationConnections.js";

const require = createRequire(import.meta.url);
const wasm = readFileSync(join(dirname(require.resolve("@betteroffice/pptx")), "generated/pptx_wasm_lean_bg.wasm"));
const fixture = readFileSync("qa-ui-auto-tests/fixtures/taoffice/ppt-review.pptx");
const layout = "ppt/slideLayouts/slideLayout1.xml";
const empty = new Map();

async function apply(bytes, command) {
  const original = openPresentation(bytes);
  const edited = await editSlideStructure(wasm, bytes, command);
  return checkedSlideStructure(original, edited, command);
}

describe("PowerPoint slide structure", () => {
  it("inserts a slide based on a registered layout and keeps the original parts", async () => {
    const original = openPresentation(fixture);
    expect(slideLayouts(original)).toContainEqual({ id: layout, name: "DEFAULT", type: null });
    const { presentation, selection } = await apply(fixture, { type: "insert", index: 0, layout });
    expect(presentation.slides.map(({ path }) => path)).toEqual(["ppt/slides/slide1.xml", selection, "ppt/slides/slide2.xml"]);
    const bytes = savePresentationCopy(presentation, empty);
    const parts = unzipSync(bytes);
    for (const untouched of [layout, "ppt/slides/slide1.xml", "ppt/slides/slide2.xml", "ppt/charts/chart1.xml"]) {
      expect(parts[untouched]).toEqual(original.parts[untouched]);
    }
    expect(strFromU8(parts["docProps/app.xml"])).toContain("<Slides>3</Slides>");
    expect(openPresentation(bytes).slides).toHaveLength(3);
  });

  it("materializes editable title and body placeholders without changing the layout", async () => {
    const source = unzipSync(fixture);
    const shapes = ["title", "body"].map((type, index) => `
      <p:sp><p:nvSpPr><p:cNvPr id="${index + 2}" name="${type}"/><p:cNvSpPr/><p:nvPr>
      <p:ph type="${type}" idx="${index}"/></p:nvPr></p:nvSpPr>
      <p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p/></p:txBody></p:sp>`).join("");
    source[layout] = strToU8(strFromU8(source[layout]).replace("</p:spTree>", shapes + "</p:spTree>"));
    const { presentation } = await apply(zipSync(source), { type: "insert", index: 0, layout });
    const [title, body] = presentation.slides[1].paragraphs;
    expect([title.text, body.text]).toEqual(["", ""]);
    const edited = savePresentationCopy(presentation, new Map([[title.id, "交付安排"], [body.id, "Confirm the schedule"]]));
    expect(openPresentation(edited).slides[1].visible).toEqual(["交付安排", "Confirm the schedule"]);
    expect(strFromU8(unzipSync(edited)[layout])).toBe(strFromU8(source[layout]));
  });

  it("duplicates the current text and speaker notes, then deletes the source without orphaning its shared chart", async () => {
    const original = openPresentation(fixture);
    const appendix = original.slides[1];
    const edited = savePresentationCopy(original, new Map([
      [appendix.paragraphs[0].id, "Delivery check"], [appendix.notes.key, "Current speaker notes"],
    ]));
    const duplicate = await apply(edited, { type: "duplicate", index: 1 });
    expect(duplicate.presentation.slides[2].visible[0]).toBe("Delivery check");
    expect(duplicate.presentation.slides[2].notes.text).toBe("Current speaker notes");
    expect(duplicate.presentation.slides[2].notes.path).not.toBe(appendix.notes.path);
    const continued = savePresentationCopy(duplicate.presentation, empty);
    const deletion = await apply(continued, { type: "delete", index: 1 });
    const remaining = openPresentation(savePresentationCopy(deletion.presentation, empty));
    expect(remaining.slides.map(({ path }) => path)).toEqual([original.slides[0].path, duplicate.selection]);
    expect(remaining.parts[appendix.path]).toBeUndefined();
    expect(remaining.parts[appendix.notes.path]).toBeUndefined();
    expect(remaining.parts["ppt/charts/chart1.xml"]).toEqual(original.parts["ppt/charts/chart1.xml"]);
    expect(remaining.slides[1].notes.text).toBe("Current speaker notes");
  });

  it("rejects unrequested changes to an original slide", async () => {
    const command = { type: "insert", index: 0, layout };
    const candidate = unzipSync(await editSlideStructure(wasm, fixture, command));
    candidate["ppt/slides/slide1.xml"] = strToU8(strFromU8(candidate["ppt/slides/slide1.xml"]).replace("Quarterly review", "Another title"));
    expect(() => checkedSlideStructure(openPresentation(fixture), zipSync(candidate), command)).toThrow(/change other content/);
  });

  it("adds a distinct canvas text box and retains its position, text and nearby slide content after saving", async () => {
    const original = openPresentation(fixture);
    const command = { type: "textBox", index: 1, name: "Text box" };
    const bytes = await editSlideStructure(wasm, fixture, command);
    const { presentation, shapeId } = checkedCanvasShapeInsertion(original, bytes, command.index, true);
    const [appendix] = presentation.slides.slice(1);
    const target = canvasTextBoxes(presentation, appendix).find((item) => item.id === shapeId);
    expect(target.name).toBe("Text box");
    expect(canvasTextBoxes(original, original.slides[1]).map(({ id }) => id)).not.toContain(shapeId);
    const text = new Map([[target.paragraphs[0].id, "更新的交付文本"]]);
    const reopened = openPresentation(savePresentationCopy(presentation, text));
    const copied = canvasTextBoxes(reopened, reopened.slides[1]).find((item) => item.id === shapeId);
    expect(copied).toMatchObject({ style: target.style, paragraphs: [{ text: "更新的交付文本" }] });
    expect(reopened.slides[1].visible).toContain("Delivery appendix");
    expect(reopened.parts[original.slides[0].path]).toEqual(original.parts[original.slides[0].path]);
    expect(reopened.parts["ppt/charts/chart1.xml"]).toEqual(original.parts["ppt/charts/chart1.xml"]);
  });

  it("adds a movable and connectable rectangle to the selected slide", async () => {
    const original = openPresentation(fixture);
    const command = { type: "shape", index: 1, name: "Rectangle" };
    const result = await editSlideStructure(wasm, fixture, command);
    const { presentation, shapeId } = checkedCanvasShapeInsertion(original, result, command.index, false);
    const saved = openPresentation(savePresentationCopy(presentation, empty));
    const box = canvasTextBoxes(saved, saved.slides[1]).find(({ id }) => id === shapeId);
    expect(box).toMatchObject({ name: "Rectangle", move: true, resize: true, connectable: true, paragraphs: [] });
    expect(saved.slides[1].visible).toEqual(original.slides[1].visible);
    for (const [part, bytes] of Object.entries(original.parts)) {
      if (part !== original.slides[1].path) expect(saved.parts[part], part).toEqual(bytes);
    }
  });

  it("adds a rectangle to a slide with an attached connector", async () => {
    const source = openPresentation(fixture);
    const { path } = source.slides[0];
    const endpoints = [{ start: "3", end: "4" }];
    const bytes = savePresentationCopy(source, new Map([[slideConnectorKey(path), endpoints]]));
    const original = openPresentation(bytes);
    const command = { type: "shape", index: 0, name: "Rectangle" };
    const result = await editSlideStructure(wasm, bytes, command);
    const { presentation, shapeId } = checkedCanvasShapeInsertion(original, result, command.index, false);
    expect(canvasTextBoxes(presentation, presentation.slides[0]).find(({ id }) => id === shapeId))
      .toMatchObject({ name: "Rectangle", move: true, resize: true, connectable: true });
    expect(readSlideConnectors(presentation.parts, path)).toEqual(endpoints);
  });
});
