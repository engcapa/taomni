import {
  checkedRelationships, encoder, internalTarget, parseXml, PRESENTATION_NS, relationshipPart, relationships,
} from "./presentationOpc.js";
import { slideRelationshipId } from "./presentationOrder.js";

const namespaces = [...PRESENTATION_NS];
const child = (parent, name) => Array.from(parent?.children ?? [])
  .find((element) => element.namespaceURI === parent.namespaceURI && element.localName === name);
const bytes = (root) => encoder.encode(new XMLSerializer().serializeToString(root));

function links(parts, owner) {
  return checkedRelationships(relationships(parts, relationshipPart(owner)));
}

function oneLayoutLink(parts, slide) {
  const layouts = Array.from(links(parts, slide).values())
    .filter((link) => internalTarget(slide, link, "slideLayout"));
  return layouts.length === 1 ? layouts[0] : null;
}

export function slideLayouts({ parts, file, editable }) {
  if (!editable) return [];
  try {
    const layouts = new Map();
    const root = parseXml(parts[file], "presentation", namespaces);
    const rootLinks = links(parts, file);
    for (const master of child(root, "sldMasterIdLst")?.children ?? []) {
      const path = internalTarget(file, rootLinks.get(slideRelationshipId(master)), "slideMaster");
      if (!path) continue;
      const masterRoot = parseXml(parts[path], "sldMaster", namespaces);
      const masterLinks = links(parts, path);
      for (const reference of child(masterRoot, "sldLayoutIdLst")?.children ?? []) {
        const id = internalTarget(path, masterLinks.get(slideRelationshipId(reference)), "slideLayout");
        if (!id || layouts.has(id)) continue;
        const layout = parseXml(parts[id], "sldLayout", namespaces);
        const masterTargets = Array.from(links(parts, id).values())
          .map((link) => internalTarget(id, link, "slideMaster")).filter(Boolean);
        if (masterTargets.length !== 1 || masterTargets[0] !== path) continue;
        layouts.set(id, { id, name: layout.getAttribute("matchingName") || child(layout, "cSld")?.getAttribute("name"),
          type: layout.getAttribute("type") });
      }
    }
    return [...layouts.values()];
  } catch {
    return [];
  }
}

export const slideLayoutKey = (path) => path + "#layout";

export function currentSlideLayout(parts, path) {
  try {
    return internalTarget(path, oneLayoutLink(parts, path), "slideLayout");
  } catch {
    return null;
  }
}

function placeholders(root) {
  const tree = child(child(root, "cSld"), "spTree");
  return Array.from(tree?.getElementsByTagNameNS(root.namespaceURI, "ph") ?? [], (element) => ({
    element, type: element.getAttribute("type") || "obj", index: element.getAttribute("idx") || "0",
  }));
}

const role = (type) => ({ ctrTitle: "title", obj: "body" })[type] ?? type;
const samePlaceholder = (a, b) => a.type === b.type && a.index === b.index;

function matchPlaceholders(original, targets) {
  const used = new Set();
  const changes = [];
  const unmatched = [];
  for (const placeholder of original) {
    const candidates = targets.filter((target) => samePlaceholder(placeholder, target));
    if (candidates.length > 1 || used.has(candidates[0])) return null;
    if (candidates.length) used.add(candidates[0]);
    else unmatched.push(placeholder);
  }
  for (const placeholder of unmatched) {
    const candidates = targets.filter((target) => !used.has(target) && role(target.type) === role(placeholder.type));
    const byIndex = candidates.filter((target) => target.index === placeholder.index);
    const possible = byIndex.length ? byIndex : candidates;
    if (possible.length !== 1) return null;
    used.add(possible[0]);
    changes.push([placeholder, possible[0]]);
  }
  return changes;
}

function layoutMappings(parts, slide, target) {
  const original = parseXml(parts[slide], "sld", namespaces);
  const next = parseXml(parts[target], "sldLayout", namespaces);
  return original.namespaceURI === next.namespaceURI ? matchPlaceholders(placeholders(original), placeholders(next)) : null;
}

export function availableSlideLayouts(parts, path, layouts) {
  const current = currentSlideLayout(parts, path);
  if (!current) return [];
  return layouts.map((layout) => ({
    ...layout, compatible: layout.id === current || layoutMappings(parts, path, layout.id) !== null,
  }));
}

export function applySlideLayout(parts, path, chosen, layouts) {
  const link = oneLayoutLink(parts, path);
  if (!link || !layouts.some(({ id }) => id === chosen)) throw new Error("Choose a layout registered by a slide master.");
  if (internalTarget(path, link, "slideLayout") === chosen) return;
  const changes = layoutMappings(parts, path, chosen);
  if (!changes) throw new Error("This layout is incompatible with the slide placeholders.");

  link.setAttribute("Target", "/" + chosen);
  parts[relationshipPart(path)] = bytes(link.ownerDocument.documentElement);
  for (const [placeholder, target] of changes) {
    if (placeholder.type !== target.type) placeholder.element.setAttribute("type", target.type);
    if (placeholder.index !== target.index) placeholder.element.setAttribute("idx", target.index);
  }
  if (changes.length) parts[path] = bytes(changes[0][0].element.ownerDocument.documentElement);
}
