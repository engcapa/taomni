import { parseXml, PRESENTATION_NS } from "./presentationOpc.js";
import { openPresentation } from "./presentationPackage.js";
import { DRAWING_NS } from "./presentationNotesTemplate.js";
import { shapeFrameStyle, slideShapeFrames } from "./presentationTransforms.js";
import { hasRectangleSites } from "./presentationConnections.js";
import { slideTextStylesResolver } from "./slideParagraphAlignment.js";

const namespaces = [...PRESENTATION_NS];
const first = (node, name, ns = node?.namespaceURI) => Array.from(node?.children ?? [])
  .find((child) => child.localName === name && child.namespaceURI === ns);
const idOf = (shape) => first(first(shape, "nvSpPr"), "cNvPr")?.getAttribute("id");

function shapeTree(root) {
  return first(first(root, "cSld"), "spTree");
}

export function canvasTextBoxes(presentation, slide, layout) {
  const root = parseXml(presentation.parts[slide.path], "sld", namespaces);
  const { resolve, ancestors } = slideTextStylesResolver(presentation, slide.path, root, layout);
  const boxes = [];
  for (const { shape, name, id, frame, textLocked, move, resize, picture } of slideShapeFrames(root, presentation, ancestors)) {
    const paragraphs = textLocked ? [] : slide.paragraphs.filter((paragraph) => paragraph.shapeId === id);
    const textBody = first(shape, "txBody");
    const drawingParagraphs = Array.from(textBody?.children ?? [])
      .filter((node) => node.localName === "p" && DRAWING_NS.includes(node.namespaceURI));
    const editable = paragraphs.length === drawingParagraphs.length;
    const connectable = !picture && hasRectangleSites(shape, id);
    if ((!editable || !paragraphs.length) && !move && !resize && !connectable) continue;
    const styles = editable ? paragraphs.map((paragraph, index) => {
      const node = drawingParagraphs[index];
      const properties = first(node, "pPr");
      return [paragraph.id, resolve(shape, paragraph, properties)];
    }) : [];
    boxes.push({ id, name, frame, move, resize, picture, connectable, style: shapeFrameStyle(frame, presentation),
      paragraphs: editable ? paragraphs : [], paragraphStyles: new Map(styles) });
  }
  return boxes;
}

function neutralIndent(element) {
  for (const parent of [element, ...element.getElementsByTagName("*")]) {
    if (DRAWING_NS.includes(parent.namespaceURI) && parent.localName === "t") continue;
    for (const node of Array.from(parent.childNodes)) {
      if (node.nodeType === 3 && !node.textContent.trim()) node.remove();
    }
  }
}

export function checkedCanvasShapeInsertion(before, bytes, index, textBox) {
  const after = openPresentation(bytes, before.parts);
  const path = before.slides[index]?.path;
  const fail = () => { throw new Error("The object could not be added without changing existing slide content."); };
  if (!path || after.slides[index]?.path !== path || !after.editable
    || Object.keys(after.parts).length !== Object.keys(before.parts).length
    || Object.keys(before.parts).some((part) => part !== path && before.parts[part] !== after.parts[part])) fail();

  const original = parseXml(before.parts[path], "sld", namespaces);
  const updated = parseXml(after.parts[path], "sld", namespaces);
  const retainedIds = new Set(Array.from(original.getElementsByTagNameNS(original.namespaceURI, "cNvPr"),
    (shape) => shape.getAttribute("id")));
  const created = Array.from(shapeTree(updated)?.children ?? []).filter(
    (shape) => shape.localName === "sp" && !retainedIds.has(idOf(shape)));
  const shape = created[0];
  const id = shape && idOf(shape);
  if (created.length !== 1 || !/^\d+$/u.test(id ?? "") || Number(id) < 1 || Number(id) > 0xffffffff) fail();
  const added = canvasTextBoxes(after, after.slides[index]).find((box) => box.id === id);
  if (textBox ? !added?.paragraphs.length : !added?.move || !added?.resize || !added?.connectable) fail();
  const drawingIds = Array.from(updated.getElementsByTagNameNS(updated.namespaceURI, "cNvPr"),
    (item) => Number(item.getAttribute("id")));
  if (new Set(drawingIds).size !== drawingIds.length) fail();
  shape.remove();
  neutralIndent(original);
  neutralIndent(updated);
  if (!original.isEqualNode(updated)) fail();
  return { presentation: after, selection: path, shapeId: id };
}
