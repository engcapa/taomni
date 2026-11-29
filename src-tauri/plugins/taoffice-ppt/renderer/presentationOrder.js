import { DOC_RELATIONSHIPS, encoder, parseXml, PRESENTATION_NS } from "./presentationOpc.js";

export const SLIDE_ORDER_EDIT = "slides/order";

export function slideIdList(root) {
  return Array.from(root.children).find((element) =>
    element.namespaceURI === root.namespaceURI && element.localName === "sldIdLst");
}

export function slideRelationshipId(element) {
  return DOC_RELATIONSHIPS.map((namespace) => element.getAttributeNS(namespace, "id")).find(Boolean);
}

export function moveSlide(items, from, to) {
  if (from === to || !items[from] || !items[to]) return items;
  const reordered = [...items];
  reordered.splice(from, 1);
  reordered.splice(to, 0, items[from]);
  return reordered;
}

export function slideOrder(slides, order) {
  if (order == null) return slides;
  const ids = JSON.parse(order);
  if (!Array.isArray(ids) || ids.length !== slides.length || new Set(ids).size !== slides.length) {
    throw new Error("Invalid PowerPoint slide order.");
  }
  const byId = new Map(slides.map((slide) => [slide.path, slide]));
  return ids.map((id) => {
    const slide = byId.get(id);
    if (!slide) throw new Error("The new slide order references a missing slide.");
    return slide;
  });
}

export function applySlideOrder(parts, presentation, value) {
  if (value == null) return;
  if (!presentation.canReorder) throw new Error("This presentation's slide order is read only.");
  const order = slideOrder(presentation.slides, value);
  const root = parseXml(parts[presentation.file], "presentation", [...PRESENTATION_NS]);
  const list = slideIdList(root);
  const nodes = new Map(Array.from(list.children, (node) => [slideRelationshipId(node), node]));
  // Reassign positions in the ordered list without disturbing slide relationships or IDs.
  for (const slide of order) list.append(nodes.get(slide.relationshipId));
  parts[presentation.file] = encoder.encode(new XMLSerializer().serializeToString(root));
}
