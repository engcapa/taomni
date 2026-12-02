import { readFileSync } from "node:fs";
import { unzipSync } from "fflate";
import { expect, it } from "vitest";
import { wordMeasurementParts } from "./wordMeasurementParts.js";

const input = readFileSync("qa-ui-auto-tests/fixtures/taoffice/VariousPictures.docx");
const image = "word/media/image2.png";
const body = "word/document.xml";
const relationships = "word/_rels/document.xml.rels";
function parts() {
  return { ...unzipSync(input), [image]: new Uint8Array(1024 * 1024) };
}

it("keeps actual file data separate from a large drawing's pagination input", () => {
  const source = parts();
  const measurement = wordMeasurementParts(source);
  expect(measurement[image].length).toBeLessThan(100);
  expect(source[image].length).toBe(1024 * 1024);
  for (const name of Object.keys(source).filter(name => name !== image)) expect(measurement[name]).toBe(source[name]);
  const small = unzipSync(input);
  expect(wordMeasurementParts(small)).toBe(small);
});

it("keeps large pictures when any reference may depend on intrinsic dimensions", () => {
  const shared = parts();
  shared["word/_rels/header1.xml.rels"] = shared[relationships];
  expect(wordMeasurementParts(shared)).toBe(shared);
  const implicit = parts();
  implicit[body] = new TextEncoder().encode(new TextDecoder().decode(implicit[body]).replaceAll("wp:extent", "wp:unknown"));
  expect(wordMeasurementParts(implicit)).toBe(implicit);
});
