import { parseXml, PRESENTATION_NS, encoder } from "./presentationOpc.js";
import { DRAWING_NS } from "./presentationNotesTemplate.js";

const presentationNamespaces = [...PRESENTATION_NS];
const locked = (node, attribute) => ["1", "true"].includes(node?.getAttribute(attribute));
const properties = ["x", "y", "width", "height"];
export const shapeFrameKey = (path, id) => "slide/geometry/" + path + "/" + id;

export function editShapeFrame(draft, path, box, frame) {
  const key = shapeFrameKey(path, box.id);
  const current = draft.edits.get(key) ?? box.frame;
  if (properties.every((name) => frame[name] === current[name])) return;
  draft.edit(key, properties.every((name) => frame[name] === box.frame[name]) ? box.frame : frame, box.frame);
}

function child(parent, name, namespace = parent?.namespaceURI) {
  return Array.from(parent?.children ?? []).find((node) => node.namespaceURI === namespace && node.localName === name);
}

export function slideShapeTree(root) {
  return child(child(root, "cSld"), "spTree");
}

export function slideShapes(root) {
  return Array.from(slideShapeTree(root)?.children ?? [])
    .filter((node) => node.namespaceURI === root.namespaceURI && node.localName === "sp");
}

export function shapeIdentity(shape) {
  return child(child(shape, shape.localName === "pic" ? "nvPicPr" : "nvSpPr"), "cNvPr");
}

function shapeTransform(shape) {
  if (!shape) return null;
  const transform = DRAWING_NS.map((ns) => child(child(shape, "spPr"), "xfrm", ns)).find(Boolean);
  if (!transform || Number(transform.getAttribute("rot") ?? 0) !== 0
    || locked(transform, "flipH") || locked(transform, "flipV")) return null;
  const position = child(transform, "off");
  const extent = child(transform, "ext");
  if (!position || !extent) return null;
  const values = [position.getAttribute("x"), position.getAttribute("y"), extent.getAttribute("cx"), extent.getAttribute("cy")];
  if (values.some((value) => !/^-?\d+$/u.test(value ?? ""))) return null;
  const [x, y, width, height] = values.map(Number);
  return { position, extent, frame: { x, y, width, height } };
}

export function validShapeFrame(presentation, frame) {
  return properties.every((name) => Number.isSafeInteger(frame?.[name]))
    && frame.x >= 0 && frame.y >= 0 && frame.width > 0 && frame.height > 0
    && frame.x + frame.width <= presentation.widthEmu && frame.y + frame.height <= presentation.heightEmu;
}

function connectedShapes(root) {
  return new Set(DRAWING_NS.flatMap((namespace) => ["stCxn", "endCxn"].flatMap((tag) =>
    Array.from(root.getElementsByTagNameNS(namespace, tag), (node) => node.getAttribute("id")))));
}

export function slideShapeFrames(root, presentation, ancestors) {
  const ids = new Map();
  for (const properties of root.getElementsByTagNameNS(root.namespaceURI, "cNvPr")) {
    const id = properties.getAttribute("id");
    ids.set(id, (ids.get(id) ?? 0) + 1);
  }
  const connected = connectedShapes(root);
  const transformable = Array.from(slideShapeTree(root)?.children ?? [])
    .filter((shape) => shape.namespaceURI === root.namespaceURI && (shape.localName === "sp" || shape.localName === "pic"));
  return transformable.flatMap((shape) => {
    const picture = shape.localName === "pic";
    const identity = shapeIdentity(shape);
    const id = identity?.getAttribute("id");
    let transform = shapeTransform(shape);
    if (!transform && ancestors && !picture && !DRAWING_NS.some(ns => child(child(shape, "spPr"), "xfrm", ns))) {
      const inherited = ancestors(shape);
      transform = shapeTransform(inherited.layout) ?? shapeTransform(inherited.master);
    }
    if (!id || ids.get(id) !== 1 || !transform || !validShapeFrame(presentation, transform.frame)) return [];
    const properties = child(shape, picture ? "nvPicPr" : "nvSpPr");
    const specific = child(properties, picture ? "cNvPicPr" : "cNvSpPr");
    const locks = DRAWING_NS.map((namespace) => child(specific, picture ? "picLocks" : "spLocks", namespace)).find(Boolean);
    const placeholder = child(child(properties, "nvPr"), "ph");
    const movable = !placeholder && !connected.has(id);
    return [{
      id, name: identity.getAttribute("name"), shape, ...transform, picture, textLocked: picture || locked(locks, "noTextEdit"),
      move: movable && !locked(locks, "noMove"),
      resize: movable && !locked(locks, "noResize") && (picture || !locked(locks, "noChangeAspect")),
    }];
  });
}

export function patchSlideFrames(xml, slide, presentation, edits) {
  const prefix = shapeFrameKey(slide.path, "");
  const requests = [...edits].filter(([key]) => key.startsWith(prefix));
  if (!requests.length) return xml;
  const root = parseXml(encoder.encode(xml), "sld", presentationNamespaces);
  const frames = new Map(slideShapeFrames(root, presentation).map((shape) => [shape.id, shape]));
  for (const [key, next] of requests) {
    const shape = frames.get(key.slice(prefix.length));
    if (!shape || !validShapeFrame(presentation, next)
      || (!shape.move && (next.x !== shape.frame.x || next.y !== shape.frame.y))
      || (!shape.resize && (next.width !== shape.frame.width || next.height !== shape.frame.height))) {
      throw new Error("This shape cannot be moved or resized to the requested position.");
    }
    if (shape.picture) {
      const ratio = shape.frame.height / shape.frame.width;
      if (Math.abs(next.height - next.width * ratio) > (1 + ratio) / 2 + Number.EPSILON) {
        throw new Error("Resize a picture proportionally to keep its aspect ratio.");
      }
    }
    shape.position.setAttribute("x", String(next.x));
    shape.position.setAttribute("y", String(next.y));
    shape.extent.setAttribute("cx", String(next.width));
    shape.extent.setAttribute("cy", String(next.height));
  }
  return new XMLSerializer().serializeToString(root);
}

export function shapeFrameStyle(frame, { widthEmu, heightEmu }) {
  return {
    left: 100 * frame.x / widthEmu + "%", top: 100 * frame.y / heightEmu + "%",
    width: 100 * frame.width / widthEmu + "%", height: 100 * frame.height / heightEmu + "%",
  };
}
