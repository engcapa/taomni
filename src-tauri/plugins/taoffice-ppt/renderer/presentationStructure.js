import {
  checkedRelationships, CONTENT_TYPES, DOC_RELATIONSHIPS, encoder, internalTarget, parseXml,
  PRESENTATION_NS, relationshipOwner, relationshipPart, relationships, targetPath,
} from "./presentationOpc.js";
import { slideIdList, slideRelationshipId } from "./presentationOrder.js";
import { openPresentation } from "./presentationPackage.js";
import { DRAWING_NS } from "./presentationNotesTemplate.js";
import { slideParagraphs } from "./slideText.js";

export const STRUCTURE_EDIT = "slides/structure";
const manifest = "[Content_Types].xml";
const partPaths = new Set(["slide", "notesSlide"]);
const presentationNamespaces = [...PRESENTATION_NS];
const extendedProperties = "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties";
const variantTypes = "http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes";
const serialize = (root) => encoder.encode(new XMLSerializer().serializeToString(root));
const child = (parent, name) => Array.from(parent?.children ?? [])
  .find((element) => element.namespaceURI === parent.namespaceURI && element.localName === name);

function links(parts, owner) {
  const file = relationshipPart(owner);
  return parts[file] ? checkedRelationships(relationships(parts, file)) : new Map();
}

function typedTargets(parts, owner, type) {
  return [...links(parts, owner).values()].map((link) => internalTarget(owner, link, type)).filter(Boolean);
}

export function slideLayouts({ parts, file, canReorder }) {
  if (!canReorder) return [];
  try {
    const registered = new Set();
    const layouts = [];
    const root = parseXml(parts[file], "presentation", presentationNamespaces);
    const rootLinks = links(parts, file);
    for (const master of child(root, "sldMasterIdLst")?.children ?? []) {
      const path = internalTarget(file, rootLinks.get(slideRelationshipId(master)), "slideMaster");
      if (!path) continue;
      const masterRoot = parseXml(parts[path], "sldMaster", presentationNamespaces);
      const masterLinks = links(parts, path);
      for (const reference of child(masterRoot, "sldLayoutIdLst")?.children ?? []) {
        const id = internalTarget(path, masterLinks.get(slideRelationshipId(reference)), "slideLayout");
        if (!id || registered.has(id)) continue;
        const layout = parseXml(parts[id], "sldLayout", presentationNamespaces);
        registered.add(id);
        layouts.push({ id, name: layout.getAttribute("matchingName") || child(layout, "cSld")?.getAttribute("name"),
          type: layout.getAttribute("type") });
      }
    }
    return layouts;
  } catch {
    return [];
  }
}

function rejected() {
  throw new Error("The slide operation would change other content or leave an invalid PowerPoint relationship.");
}

function definitions(parts) {
  const root = parseXml(parts[manifest], "Types", [CONTENT_TYPES]);
  const types = new Map();
  for (const item of root.children) {
    const key = item.localName === "Override" ? item.getAttribute("PartName") : item.getAttribute("Extension");
    if (!key || types.has(key)) rejected();
    types.set(key, item.getAttribute("ContentType"));
  }
  return types;
}

function assertContentTypes(before, after, added, removed) {
  const previous = definitions(before);
  const current = definitions(after);
  for (const [key, value] of previous) {
    if (!removed.has(key.slice(1)) && current.get(key) !== value) rejected();
    if (removed.has(key.slice(1)) && current.has(key)) rejected();
  }
  for (const [key, value] of current) {
    if (previous.has(key)) continue;
    if (!key.startsWith("/") || !added.has(key.slice(1))
      || ![...partPaths].some((type) => value === "application/vnd.openxmlformats-officedocument.presentationml." + type + "+xml")) {
      rejected();
    }
  }
  for (const path of added) {
    if (!path.endsWith(".rels") && !current.has("/" + path)) rejected();
  }
}

function relationSignature(owner, link) {
  if (!link) return "";
  return JSON.stringify([link.getAttribute("Type"), link.getAttribute("TargetMode") ?? "Internal",
    targetPath(owner, link.getAttribute("Target"), link.getAttribute("TargetMode")) ?? link.getAttribute("Target")]);
}

function assertPresentationLinks(before, after, added, removed) {
  const file = before.file;
  const previous = links(before.parts, file);
  const current = links(after.parts, file);
  for (const [id, link] of previous) {
    if (removed.has(internalTarget(file, link, "slide"))) {
      if (current.has(id)) rejected();
    } else if (relationSignature(file, link) !== relationSignature(file, current.get(id))) {
      rejected();
    }
  }
  for (const [id, link] of current) {
    if (!previous.has(id) && !added.has(internalTarget(file, link, "slide"))) rejected();
  }
}

function assertSlideIds(before, after) {
  const previous = parseXml(before.parts[before.file], "presentation", presentationNamespaces);
  const current = parseXml(after.parts[after.file], "presentation", presentationNamespaces);
  const oldList = slideIdList(previous);
  const newList = slideIdList(current);
  const oldIds = new Map(Array.from(oldList.children, (node) => [slideRelationshipId(node), node.getAttribute("id")]));
  const ids = new Set();
  for (const node of newList.children) {
    const id = node.getAttribute("id");
    const oldId = oldIds.get(slideRelationshipId(node));
    if (!/^\d+$/u.test(id) || Number(id) < 256 || Number(id) > 2147483647 || ids.has(Number(id))
      || (oldId && oldId !== id)) rejected();
    ids.add(Number(id));
  }
  oldList.remove();
  newList.remove();
  for (const element of [previous, current]) {
    for (const item of [element, ...element.getElementsByTagName("*")]) {
      for (const node of Array.from(item.childNodes)) {
        if (node.nodeType === 3 && !node.textContent.trim()) node.remove();
      }
    }
  }
  if (!previous.isEqualNode(current)) rejected();
  const rels = links(after.parts, after.file);
  for (const element of current.getElementsByTagName("*")) {
    for (const attr of element.attributes) {
      if (DOC_RELATIONSHIPS.includes(attr.namespaceURI) && !rels.has(attr.value)) rejected();
    }
  }
}

function descendants(parts, from, protectedSlides) {
  const remaining = [from];
  const visited = new Set();
  while (remaining.length) {
    const owner = remaining.pop();
    if (visited.has(owner) || protectedSlides.has(owner)) continue;
    visited.add(owner);
    if (parts[relationshipPart(owner)]) visited.add(relationshipPart(owner));
    for (const link of links(parts, owner).values()) {
      const type = link.getAttribute("Type");
      if (/\/(?:slideLayout|slideMaster|notesMaster|theme)$/u.test(type)) continue;
      const target = targetPath(owner, link.getAttribute("Target"), link.getAttribute("TargetMode"));
      if (target && parts[target]) remaining.push(target);
    }
  }
  return visited;
}

function updateCounts(after, before) {
  const path = "docProps/app.xml";
  if (!after.parts[path]) return;
  const root = parseXml(after.parts[path], "Properties", [extendedProperties]);
  const counts = [
    ["Slides", after.slides.length],
    ["Notes", after.slides.filter(({ notes }) => notes.path).length],
    ["HiddenSlides", after.slides.filter(({ path }) => ["0", "false"].includes(
      parseXml(after.parts[path], "sld", presentationNamespaces).getAttribute("show"))).length],
  ];
  for (const [tag, count] of counts) {
    const item = child(root, tag);
    if (item) item.textContent = String(count);
  }
  const vector = (name) => child(root, name)?.getElementsByTagNameNS(variantTypes, "vector")[0];
  const headings = vector("HeadingPairs");
  const titles = vector("TitlesOfParts");
  let offset = 0;
  for (let i = 0; headings && titles && i + 1 < headings.children.length; i += 2) {
    const label = headings.children[i].firstElementChild?.textContent;
    const count = headings.children[i + 1].firstElementChild;
    const length = Number(count?.textContent ?? NaN);
    if (!Number.isSafeInteger(length) || length < 0 || offset + length > titles.children.length) break;
    if (label === "Slide Titles" && length === before.slides.length) {
      const previous = new Map(before.slides.map(({ path }, i) => [path, titles.children[offset + i].textContent]));
      const insertion = titles.children[offset + length] ?? null;
      Array.from(titles.children).slice(offset, offset + length).forEach((title) => title.remove());
      after.slides.forEach(({ path }, index) => {
        const title = root.ownerDocument.createElementNS(variantTypes, "vt:lpstr");
        title.textContent = previous.get(path) ?? "Slide " + (index + 1);
        titles.insertBefore(title, insertion);
      });
      count.textContent = String(after.slides.length);
      titles.setAttribute("size", String(titles.children.length));
      break;
    }
    offset += length;
  }
  after.parts[path] = serialize(root);
}

function insertTextPlaceholders(presentation, slide, layout) {
  const master = parseXml(presentation.parts[layout], "sldLayout", presentationNamespaces);
  const root = parseXml(presentation.parts[slide.path], "sld", presentationNamespaces);
  const tree = child(child(root, "cSld"), "spTree");
  const layoutTree = child(child(master, "cSld"), "spTree");
  if (!tree || !layoutTree || master.namespaceURI !== root.namespaceURI) rejected();
  const ns = root.namespaceURI;
  const drawing = ns === presentationNamespaces[0] ? DRAWING_NS[0] : DRAWING_NS[1];
  const doc = root.ownerDocument;
  const shapeIds = Array.from(tree.getElementsByTagNameNS(ns, "cNvPr"), (node) => Number(node.getAttribute("id")));
  let id = Math.max(0, ...shapeIds) + 1;
  let changed = false;
  for (const source of layoutTree.children) {
    if (source.namespaceURI !== ns || source.localName !== "sp") continue;
    const placeholder = child(child(child(source, "nvSpPr"), "nvPr"), "ph");
    if (!placeholder || !["title", "ctrTitle", "subTitle", "body", "obj"].includes(placeholder.getAttribute("type") ?? "obj")) continue;
    const signature = (node) => (node?.getAttribute("type") ?? "obj") + "/" + (node?.getAttribute("idx") ?? "0");
    if (Array.from(tree.getElementsByTagNameNS(ns, "ph")).some((node) => signature(node) === signature(placeholder))) continue;
    const shape = doc.createElementNS(ns, "p:sp");
    const nonVisual = doc.createElementNS(ns, "p:nvSpPr");
    const properties = doc.createElementNS(ns, "p:cNvPr");
    properties.setAttribute("id", String(id++));
    properties.setAttribute("name", child(child(source, "nvSpPr"), "cNvPr")?.getAttribute("name") ?? "Text placeholder");
    const nvPr = doc.createElementNS(ns, "p:nvPr");
    nvPr.append(doc.importNode(placeholder, true));
    nonVisual.append(properties, doc.createElementNS(ns, "p:cNvSpPr"), nvPr);
    const textBody = doc.createElementNS(ns, "p:txBody");
    const paragraph = doc.createElementNS(drawing, "a:p");
    const run = doc.createElementNS(drawing, "a:r");
    run.append(doc.createElementNS(drawing, "a:t"));
    paragraph.append(run);
    textBody.append(doc.createElementNS(drawing, "a:bodyPr"), doc.createElementNS(drawing, "a:lstStyle"), paragraph);
    shape.append(nonVisual, doc.createElementNS(ns, "p:spPr"), textBody);
    tree.insertBefore(shape, child(tree, "extLst") ?? null);
    changed = true;
  }
  if (!changed) return;
  const index = presentation.slides.indexOf(slide);
  const xml = new XMLSerializer().serializeToString(root);
  const { paragraphs, visible } = slideParagraphs(xml);
  presentation.parts[slide.path] = encoder.encode(xml);
  presentation.slides[index] = { ...slide, xml, visible,
    paragraphs: paragraphs.map((paragraph) => ({ ...paragraph, id: index + "/" + paragraph.index })) };
}

export function checkedSlideStructure(before, bytes, { type, index, layout }) {
  const after = openPresentation(bytes, before.parts);
  const original = before.slides[index];
  const deleting = type === "delete";
  const inserting = type === "insert";
  const addedSlide = deleting ? null : after.slides[index + 1];
  const expected = before.slides.map(({ path }) => path);
  if (!original || after.file !== before.file || !after.editable || !after.canReorder) rejected();
  if (deleting) expected.splice(index, 1);
  else expected.splice(index + 1, 0, addedSlide?.path);
  if (after.slides.length !== expected.length || after.slides.some(({ path }, i) => path !== expected[i])) rejected();

  const added = new Set(Object.keys(after.parts).filter((path) => !(path in before.parts)));
  const removed = new Set(Object.keys(before.parts).filter((path) => !(path in after.parts)));
  if (deleting) {
    const allowed = descendants(before.parts, original.path, new Set(expected));
    if (!removed.has(original.path) || added.size || [...removed].some((path) => !allowed.has(path))) rejected();
  } else {
    if (!addedSlide || !added.has(addedSlide.path) || removed.size) rejected();
    const allowed = new Set([addedSlide.path, relationshipPart(addedSlide.path)]);
    const notes = addedSlide.notes.path;
    if (notes) {
      allowed.add(notes);
      allowed.add(relationshipPart(notes));
      if (!added.has(notes) || !typedTargets(after.parts, notes, "slide").includes(addedSlide.path)) rejected();
    }
    const targetLayouts = typedTargets(after.parts, addedSlide.path, "slideLayout");
    const expectedLayout = inserting ? layout : typedTargets(before.parts, original.path, "slideLayout")[0];
    if (targetLayouts.length !== 1 || targetLayouts[0] !== expectedLayout || !after.parts[expectedLayout]
      || (!inserting && addedSlide.notes.text !== original.notes.text)
      || [...added].some((path) => !allowed.has(path))) rejected();
  }
  const mutable = new Set([manifest, before.file, relationshipPart(before.file)]);
  for (const [path, part] of Object.entries(after.parts)) {
    if (!added.has(path) && !mutable.has(path) && part !== before.parts[path]) rejected();
    if (!path.endsWith(".rels") || (path !== relationshipPart(before.file) && !added.has(path) && !removed.size)) continue;
    const owner = relationshipOwner(path);
    for (const link of checkedRelationships(relationships(after.parts, path)).values()) {
      const target = targetPath(owner, link.getAttribute("Target"), link.getAttribute("TargetMode"));
      if (target && (removed.has(target) || (added.has(path) && !after.parts[target]))) rejected();
    }
  }
  assertContentTypes(before.parts, after.parts, added, removed);
  assertPresentationLinks(before, after, added, removed);
  assertSlideIds(before, after);
  if (inserting) insertTextPlaceholders(after, addedSlide, layout);
  updateCounts(after, before);
  return {
    presentation: after,
    selection: deleting ? after.slides[Math.max(0, index - 1)].path : addedSlide.path,
  };
}
