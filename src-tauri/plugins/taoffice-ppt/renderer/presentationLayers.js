import { encoder, parseXml, PRESENTATION_NS } from "./presentationOpc.js";
import { slideShapeTree, validShapeFrame } from "./presentationTransforms.js";

const namespaces = [...PRESENTATION_NS];
const drawable = new Set(["sp", "pic", "grpSp", "graphicFrame", "cxnSp", "contentPart"]);

export const pictureLayerKey = (path) => "slide/object-order/" + path;

function drawables(root) {
  const nodes = Array.from(slideShapeTree(root)?.children ?? []).filter((item) =>
    item.namespaceURI === root.namespaceURI && drawable.has(item.localName));
  const identities = nodes.map((item) => Array.from(item.firstElementChild?.children ?? [])
    .find((entry) => entry.namespaceURI === root.namespaceURI && entry.localName === "cNvPr")?.getAttribute("id"));
  if (identities.some((id) => !/^\d{1,10}$/u.test(id ?? "")) || new Set(identities).size !== nodes.length) return new Map();
  return new Map(identities.map((id, index) => [id, nodes[index]]));
}

export function pictureLayers(bytes) {
  return [...drawables(parseXml(bytes, "sld", namespaces)).keys()].join(",");
}

export function movePictureLayer(order, id, direction) {
  const items = order ? order.split(",") : [];
  const index = items.indexOf(id);
  const target = index + direction;
  if (index < 0 || target < 0 || target >= items.length) return order;
  [items[index], items[target]] = [items[target], items[index]];
  return items.join(",");
}

export function movePictureLayerEdge(order, id, edge) {
  const items = order ? order.split(",") : [];
  const index = items.indexOf(id);
  if (index < 0) return order;
  const target = edge === "front" ? items.length - 1 : 0;
  if (index === target) return order;
  items.splice(index, 1);
  if (edge === "front") items.push(id);
  else items.unshift(id);
  return items.join(",");
}

export function sortCanvasBoxes(boxes, order) {
  if (!order) return boxes;
  const position = new Map(order.split(",").map((id, index) => [id, index]));
  return [...boxes].sort((first, second) => (position.get(first.id) ?? Infinity) - (position.get(second.id) ?? Infinity));
}

export function patchPictureLayers(xml, requested) {
  if (!requested) return xml;
  const root = parseXml(encoder.encode(xml), "sld", namespaces);
  const nodes = drawables(root);
  const order = requested.split(",");
  const fixedOrder = (ids) => [...ids].filter((id) => nodes.get(id).localName !== "pic").join(",");
  if (order.length !== nodes.size || new Set(order).size !== nodes.size || order.some((id) => !nodes.has(id))
    || fixedOrder(order) !== fixedOrder(nodes.keys())) throw new Error("The picture order no longer matches this slide.");
  const slots = Array.from(nodes.values(), (element) => {
    const slot = root.ownerDocument.createComment("");
    element.replaceWith(slot);
    return slot;
  });
  order.forEach((id, index) => slots[index].replaceWith(nodes.get(id)));
  return new XMLSerializer().serializeToString(root);
}

export function alignPicture(frame, target, side, dimensions) {
  const next = { ...frame };
  switch (side) {
    case "left": next.x = target.x; break;
    case "center": next.x = Math.round(target.x + (target.width - frame.width) / 2); break;
    case "right": next.x = target.x + target.width - frame.width; break;
    case "top": next.y = target.y; break;
    case "middle": next.y = Math.round(target.y + (target.height - frame.height) / 2); break;
    case "bottom": next.y = target.y + target.height - frame.height; break;
    default: return null;
  }
  return validShapeFrame(dimensions, next) ? next : null;
}
