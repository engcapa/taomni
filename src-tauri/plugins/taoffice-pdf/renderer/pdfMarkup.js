import { PDFHexString, PDFName } from "@cantoo/pdf-lib";
import { PDF_MARKUP_APPEARANCE, PDF_TEXT_MARKUP_LIMIT, textMarkupLine } from "./pdfTextMarkup.js";

export const PDF_MARKUP_TOOLS = ["highlight", "box", "ink", "note"];
const STROKE = {
  highlight: [1, 0.78, 0.19], box: [0.12, 0.42, 0.8],
  ink: [0.13, 0.32, 0.71], note: [0.91, 0.65, 0.17],
};

export function markupBounds(points, padding = 0) {
  return [
    Math.min(...points.map(([x]) => x)) - padding,
    Math.min(...points.map(([, y]) => y)) - padding,
    Math.max(...points.map(([x]) => x)) + padding,
    Math.max(...points.map(([, y]) => y)) + padding,
  ];
}

function number(value) {
  if (!Number.isFinite(value)) throw new Error("An annotation has invalid coordinates.");
  return Number(value.toFixed(3));
}

function markupShape(kind, points) {
  const bounds = markupBounds(points, kind === "ink" || kind === "box" ? 2 : 0);
  if (kind === "note") {
    const [[x, y]] = points;
    return { rect: [x, y - 16, x + 16, y], draw: "0.75 0.75 14.5 14.5 re S", subtype: "Text" };
  }
  const [left, bottom, right, top] = bounds;
  const width = right - left;
  const height = top - bottom;
  if (kind === "highlight") {
    return { rect: bounds, subtype: "Highlight", draw: `/Fade gs 0 0 ${number(width)} ${number(height)} re f`,
      quad: [left, top, right, top, left, bottom, right, bottom] };
  }
  if (kind === "box") {
    return { rect: bounds, subtype: "Square",
      draw: `1.5 w 2 2 ${number(width - 4)} ${number(height - 4)} re S` };
  }
  return {
    rect: bounds, subtype: "Ink", ink: [points.flat()],
    draw: "1.75 w 1 J 1 j " + points.map(([x, y], index) =>
      `${number(x - left)} ${number(y - bottom)} ${index === 0 ? "m" : "l"}`).join(" ") + " S",
  };
}

function textMarkupShape(kind, quads) {
  const subtype = PDF_MARKUP_APPEARANCE[kind]?.subtype;
  if (!subtype || !quads.length || quads.length > PDF_TEXT_MARKUP_LIMIT ||
    quads.some((quad) => quad.length !== 8 || !quad.every(Number.isFinite))) {
    throw new Error("The PDF text markup is incomplete.");
  }
  const corners = quads.flatMap(([x1, y1, x2, y2, x3, y3, x4, y4]) => [[x1, y1], [x2, y2], [x3, y3], [x4, y4]]);
  const rect = markupBounds(corners, kind === "highlight" ? 0 : 1.5);
  const [left, bottom] = rect;
  const path = ([[x, y], ...rest]) => [
    `${number(x - left)} ${number(y - bottom)} m`,
    ...rest.map(([a, b]) => `${number(a - left)} ${number(b - bottom)} l`),
  ].join(" ");
  const draw = kind === "highlight"
    ? "/Fade gs " + quads.map((quad) => path([0, 2, 6, 4].map((index) => quad.slice(index, index + 2))) + " h f").join("\n")
    : quads.map((quad) => {
      const line = textMarkupLine(quad, kind);
      return `${number(line.width)} w ${path(line.points)} S`;
    }).join("\n");
  return { subtype, rect, draw, quad: quads.flat() };
}

function markupColor(kind, quads, color) {
  if (!quads) return STROKE[kind];
  const hex = color ?? PDF_MARKUP_APPEARANCE[kind].color;
  if (!/^#[0-9a-f]{6}$/i.test(hex)) throw new Error("The PDF annotation color is invalid.");
  return [1, 3, 5].map((offset) => parseInt(hex.slice(offset, offset + 2), 16) / 255);
}

export function appendPdfMarkup(pdf, page, { kind, points, text, quads, color }) {
  if (!quads && (!PDF_MARKUP_TOOLS.includes(kind) || !points?.length || points.length > 512 ||
    (kind === "note" ? !text?.trim() || text.length > 1000 : points.length < 2))) {
    throw new Error("The PDF annotation is incomplete.");
  }
  const shape = quads ? textMarkupShape(kind, quads) : markupShape(kind, points);
  const [x1, y1, x2, y2] = shape.rect.map(number);
  if (x2 <= x1 || y2 <= y1) throw new Error("The PDF annotation has no area.");
  const { context } = pdf;
  const rgb = markupColor(kind, quads, color);
  const channels = rgb.join(" ");
  const appearance = context.register(context.flateStream(`q ${channels} RG ${channels} rg ${shape.draw} Q`, {
    Type: "XObject", Subtype: "Form", BBox: [0, 0, x2 - x1, y2 - y1],
    Resources: kind === "highlight" ? { ExtGState: { Fade: { Type: "ExtGState", ca: quads ? 0.35 : 0.32, BM: "Multiply" } } } : {},
  }));
  const annotation = context.obj({
    Type: "Annot", Subtype: shape.subtype, Rect: [x1, y1, x2, y2], P: page.ref,
    C: rgb, F: 4, AP: { N: appearance },
  });
  if (shape.quad) annotation.set(PDFName.of("QuadPoints"), context.obj(shape.quad));
  if (shape.ink) annotation.set(PDFName.of("InkList"), context.obj(shape.ink));
  if (text) annotation.set(PDFName.of("Contents"), PDFHexString.fromText(text));
  if (kind === "note") annotation.set(PDFName.of("Name"), PDFName.of("Comment"));
  page.node.addAnnot(context.register(annotation));
}
