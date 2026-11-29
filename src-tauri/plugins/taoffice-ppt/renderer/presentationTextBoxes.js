import { parseXml, PRESENTATION_NS } from "./presentationOpc.js";
import { openPresentation } from "./presentationPackage.js";
import { DRAWING_NS } from "./presentationNotesTemplate.js";

const namespaces = [...PRESENTATION_NS];
const first = (node, name, ns = node?.namespaceURI) => Array.from(node?.children ?? [])
  .find((child) => child.localName === name && child.namespaceURI === ns);
const idOf = (shape) => first(first(shape, "nvSpPr"), "cNvPr")?.getAttribute("id");

function geometry(shape) {
  const properties = first(shape, "spPr");
  const transform = DRAWING_NS.map((ns) => first(properties, "xfrm", ns)).find(Boolean);
  if (!transform || Number(transform.getAttribute("rot")) || ["flipH", "flipV"].some(
    (name) => ["1", "true"].includes(transform.getAttribute(name)))) return null;
  const position = first(transform, "off");
  const extent = first(transform, "ext");
  if (!position || !extent) return null;
  const numbers = [position.getAttribute("x"), position.getAttribute("y"), extent.getAttribute("cx"), extent.getAttribute("cy")];
  if (numbers.some((value) => !/^-?\d+$/u.test(value ?? ""))) return null;
  const [x, y, width, height] = numbers.map(Number);
  return numbers.every((value) => Number.isSafeInteger(Number(value))) && width > 0 && height > 0 ? { x, y, width, height } : null;
}

function shapeTree(root) {
  return first(first(root, "cSld"), "spTree");
}

export function canvasTextBoxes(presentation, slide) {
  const root = parseXml(presentation.parts[slide.path], "sld", namespaces);
  const ids = Array.from(root.getElementsByTagNameNS(root.namespaceURI, "cNvPr"), (item) => item.getAttribute("id"));
  if (new Set(ids).size !== ids.length) return [];
  const boxes = [];
  for (const shape of shapeTree(root)?.children ?? []) {
    if (shape.localName !== "sp" || shape.namespaceURI !== root.namespaceURI) continue;
    const name = first(first(shape, "nvSpPr"), "cNvPr")?.getAttribute("name");
    const id = idOf(shape);
    const paragraphs = slide.paragraphs.filter((paragraph) => paragraph.shapeId === id);
    const textBody = first(shape, "txBody");
    const editable = paragraphs.length && paragraphs.length === Array.from(textBody?.children ?? [])
      .filter((node) => node.localName === "p" && DRAWING_NS.includes(node.namespaceURI)).length;
    const locks = first(first(shape, "nvSpPr"), "cNvSpPr");
    if (!id || !editable || [...(locks?.children ?? [])].some((node) => ["1", "true"].includes(node.getAttribute("noTextEdit")))) continue;
    const bounds = geometry(shape);
    if (!bounds || bounds.x < 0 || bounds.y < 0 || bounds.x + bounds.width > presentation.widthEmu
      || bounds.y + bounds.height > presentation.heightEmu) continue;
    const { widthEmu, heightEmu } = presentation;
    const style = { left: 100 * bounds.x / widthEmu + "%", top: 100 * bounds.y / heightEmu + "%",
      width: 100 * bounds.width / widthEmu + "%", height: 100 * bounds.height / heightEmu + "%" };
    boxes.push({ id, name, style, paragraphs });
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

export function checkedTextBoxInsertion(before, bytes, index) {
  const after = openPresentation(bytes, before.parts);
  const path = before.slides[index]?.path;
  const fail = () => { throw new Error("The text box could not be saved without changing existing slide content."); };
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
  if (created.length !== 1 || !/^\d+$/u.test(id ?? "") || Number(id) < 1 || Number(id) > 0xffffffff
    || !canvasTextBoxes(after, after.slides[index]).some((box) => box.id === id)) fail();
  const drawingIds = Array.from(updated.getElementsByTagNameNS(updated.namespaceURI, "cNvPr"),
    (item) => Number(item.getAttribute("id")));
  if (new Set(drawingIds).size !== drawingIds.length) fail();
  shape.remove();
  neutralIndent(original);
  neutralIndent(updated);
  if (!original.isEqualNode(updated)) fail();
  return { presentation: after, selection: path, shapeId: id };
}
