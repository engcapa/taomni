import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { unzipSync } from "fflate";
import { expect, it } from "vitest";
import { editSlideStructure } from "./presentationStructureEngine.js";
import { checkedCanvasPictureInsertion } from "./presentationPictures.js";
import { openPresentation, savePresentationCopy } from "./presentationPackage.js";
import { canvasTextBoxes } from "./presentationTextBoxes.js";
import { shapeFrameKey } from "./presentationTransforms.js";
import { alignPicture, movePictureLayer, pictureLayerKey, pictureLayers } from "./presentationLayers.js";

const require = createRequire(import.meta.url);
const wasm = readFileSync(join(dirname(require.resolve("@betteroffice/pptx")), "generated/pptx_wasm_lean_bg.wasm"));
const fixture = readFileSync("qa-ui-auto-tests/fixtures/taoffice/ppt-review.pptx");
const image = readFileSync("qa-ui-auto-tests/fixtures/taoffice/ppt-insert-picture.png");
const picture = { name: "Quarterly figure", contentType: "image/png", mediaBase64: image.toString("base64"), width: 96, height: 64 };

it("adds an embedded image and reopens its proportionally resized frame without changing the other slides", async () => {
  const original = openPresentation(fixture);
  const bytes = await editSlideStructure(wasm, fixture, { type: "picture", index: 0, picture });
  const { presentation, selection, shapeId } = checkedCanvasPictureInsertion(original, bytes, 0, picture);
  const box = canvasTextBoxes(presentation, presentation.slides[0]).find(({ id }) => id === shapeId);
  expect(box).toMatchObject({ name: picture.name, picture: true, move: true, resize: true, paragraphs: [] });
  expect(box.frame.width / box.frame.height).toBeCloseTo(1.5, 5);
  const smaller = { ...box.frame, width: Math.round(box.frame.width * 0.75), height: Math.round(box.frame.height * 0.75) };
  const key = shapeFrameKey(selection, shapeId);
  expect(() => savePresentationCopy(presentation, new Map([[key, { ...smaller, width: smaller.width - 500 }]])))
    .toThrow(/proportionally/);
  const saved = savePresentationCopy(presentation, new Map([[key, smaller]]));
  const reopened = openPresentation(saved);
  expect(canvasTextBoxes(reopened, reopened.slides[0]).find(({ id }) => id === shapeId)?.frame).toEqual(smaller);
  const parts = unzipSync(saved);
  const media = Object.keys(parts).find((part) => part.startsWith("ppt/media/") && !original.parts[part]);
  expect(Buffer.from(parts[media])).toEqual(image);
  expect(parts[original.slides[1].path]).toEqual(original.parts[original.slides[1].path]);
  expect(parts["ppt/charts/chart1.xml"]).toEqual(original.parts["ppt/charts/chart1.xml"]);
});

it("aligns a picture with another shape and changes only its layer in the drawing tree", async () => {
  const original = openPresentation(fixture);
  const bytes = await editSlideStructure(wasm, fixture, { type: "picture", index: 0, picture });
  const { presentation, selection, shapeId } = checkedCanvasPictureInsertion(original, bytes, 0, picture);
  const boxes = canvasTextBoxes(presentation, presentation.slides[0]);
  const frame = boxes.find(({ id }) => id === shapeId).frame;
  const reference = boxes.find(({ name }) => name === "Shape 2").frame;
  const aligned = alignPicture(frame, reference, "left", presentation);
  expect(aligned).toEqual({ ...frame, x: reference.x });
  const order = pictureLayers(presentation.parts[selection]);
  expect(movePictureLayer(order, shapeId, 1)).toBe(order);
  const backward = movePictureLayer(order, shapeId, -1);
  const edits = new Map([[shapeFrameKey(selection, shapeId), aligned], [pictureLayerKey(selection), backward]]);
  const saved = openPresentation(savePresentationCopy(presentation, edits));
  expect(pictureLayers(saved.parts[selection])).toBe(backward);
  expect(canvasTextBoxes(saved, saved.slides[0]).find(({ id }) => id === shapeId).frame).toEqual(aligned);
  expect(saved.parts[presentation.slides[1].path]).toEqual(presentation.parts[presentation.slides[1].path]);
  expect(() => savePresentationCopy(presentation, new Map([[pictureLayerKey(selection), order.split(",").reverse().join(",")]])))
    .toThrow(/picture order/);
});
