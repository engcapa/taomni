import {
  checkedRelationships, CONTENT_TYPES, DOC_RELATIONSHIPS, encoder, internalTarget, parseXml,
  PRESENTATION_NS, RELATIONSHIPS, relationshipPart, relationships,
} from "./presentationOpc.js";
import { DRAWING_NS, NOTES_SLIDE_TEMPLATE, notesMasterTemplate } from "./presentationNotesTemplate.js";
import { redistributeText } from "./slideTextFormat.js";

export const MAX_NOTES_TEXT = 16384;
const CONTENT_TYPE = "application/vnd.openxmlformats-officedocument.presentationml.";
const TRANSITIONAL = [...PRESENTATION_NS][0];
const child = (parent, ns, name) => Array.from(parent?.children ?? [])
  .find((element) => element.namespaceURI === ns && element.localName === name);
const serialize = (root) => encoder.encode(new XMLSerializer().serializeToString(root));
const parseNotes = (bytes) => parseXml(bytes, "notes", [...PRESENTATION_NS]);

function noteBody(root) {
  const ns = root.namespaceURI;
  const tree = child(child(root, ns, "cSld"), ns, "spTree");
  const shape = Array.from(tree?.children ?? []).find((element) => {
    if (element.namespaceURI !== ns || element.localName !== "sp") return false;
    const nv = child(child(element, ns, "nvSpPr"), ns, "nvPr");
    return child(nv, ns, "ph")?.getAttribute("type") === "body";
  });
  const body = child(shape, ns, "txBody");
  const paragraphs = Array.from(body?.children ?? [])
    .filter((element) => DRAWING_NS.includes(element.namespaceURI) && element.localName === "p");
  return { body, paragraphs };
}

function paragraphText(paragraph) {
  const drawing = paragraph.namespaceURI;
  return Array.from(paragraph.children, (element) => {
    if (element.namespaceURI !== drawing) return "";
    if (element.localName === "br") return "\n";
    return child(element, drawing, "t")?.textContent ?? "";
  }).join("");
}

function isPlainParagraph(paragraph) {
  const drawing = paragraph.namespaceURI;
  return Array.from(paragraph.children).every((node) => node.namespaceURI === drawing &&
    (["pPr", "endParaRPr"].includes(node.localName) ||
      (node.localName === "r" && !!child(node, drawing, "t") && Array.from(node.children).every((element) =>
        element.namespaceURI === drawing && ["rPr", "t"].includes(element.localName)))));
}

function singleLink(links, part, type) {
  const candidates = [...links.values()].filter((link) => DOC_RELATIONSHIPS.some(
    (namespace) => link.getAttribute("Type") === namespace + "/" + type));
  if (candidates.length > 1) throw new Error("Ambiguous PowerPoint " + type + " relationship.");
  if (!candidates.length) return null;
  const target = internalTarget(part, candidates[0], type);
  if (!target) throw new Error("Invalid PowerPoint " + type + " target.");
  return target;
}

function notesMaster(parts, file) {
  const root = parseXml(parts[file], "presentation", [...PRESENTATION_NS]);
  const ns = root.namespaceURI;
  const masterList = child(root, ns, "notesMasterIdLst");
  const rels = checkedRelationships(relationships(parts, relationshipPart(file)));
  if (masterList) {
    const master = child(masterList, ns, "notesMasterId");
    const id = DOC_RELATIONSHIPS.map((namespace) => master?.getAttributeNS(namespace, "id")).find(Boolean);
    const path = internalTarget(file, rels.get(id), "notesMaster");
    if (path && parts[path]) return { path };
    return null;
  }
  if (ns !== TRANSITIONAL || file !== "ppt/presentation.xml") return null;
  // Reuse the presentation theme, or the theme registered by its first slide master.
  const slideMaster = [...rels.values()].map((link) => internalTarget(file, link, "slideMaster")).find(Boolean);
  const theme = singleLink(rels, file, "theme") ?? (slideMaster
    ? singleLink(checkedRelationships(relationships(parts, relationshipPart(slideMaster))), slideMaster, "theme") : null);
  if (!theme || !parts[theme]) return null;
  const size = child(root, ns, "notesSz");
  const width = Number(size?.getAttribute("cx"));
  const height = Number(size?.getAttribute("cy"));
  if (!Number.isSafeInteger(width) || !Number.isSafeInteger(height) || width < 1 || height < 1) return null;
  return { theme, width, height };
}

export function readPresentationNotes(parts, file, slides) {
  let master;
  try { master = notesMaster(parts, file); } catch { master = null; }
  const owners = new Map();
  const notes = slides.map(({ path: slidePath }) => {
    const key = "notes/" + slidePath;
    try {
      const rels = checkedRelationships(relationships(parts, relationshipPart(slidePath)));
      const path = singleLink(rels, slidePath, "notesSlide");
      if (!path) return { key, text: "", editable: !!master && slidePath.startsWith("ppt/slides/") };
      const note = noteBody(parseNotes(parts[path]));
      const text = note.paragraphs.map(paragraphText).join("\n");
      const editable = !!note.body && note.paragraphs.every(isPlainParagraph) && text.length <= MAX_NOTES_TEXT;
      const model = { key, path, text, editable };
      const other = owners.get(path);
      if (other) {
        other.editable = false;
        model.editable = false;
      } else {
        owners.set(path, model);
      }
      return model;
    } catch {
      return { key, text: "", editable: false };
    }
  });
  return { master, notes };
}

function createDrawing(root, namespace, local) {
  return root.ownerDocument.createElementNS(namespace, "a:" + local);
}

function writeRunText(value, text) {
  value.textContent = text;
  if (text.trim() !== text) value.setAttributeNS("http://www.w3.org/XML/1998/namespace", "xml:space", "preserve");
}

function writeNoteText(root, text) {
  const { body, paragraphs } = noteBody(root);
  const lines = text.split("\n");
  lines.forEach((line, index) => {
    const paragraph = paragraphs[index];
    if (paragraph && line === paragraphText(paragraph)) return;
    const ns = paragraph?.namespaceURI ?? DRAWING_NS.find((namespace) => root.lookupPrefix(namespace)) ?? DRAWING_NS[0];
    const next = paragraph ?? createDrawing(root, ns, "p");
    const values = Array.from(next.children).filter((element) => element.localName === "r" && element.namespaceURI === ns)
      .map((run) => child(run, ns, "t"));
    if (values.length) {
      const spans = values.map((value) => ({ text: value.textContent }));
      const previous = spans.map(({ text }) => text).join("");
      redistributeText(spans, previous, line).forEach((text, index) => {
        if (text !== spans[index].text) writeRunText(values[index], text);
      });
    } else if (line) {
      const run = createDrawing(root, ns, "r");
      const value = createDrawing(root, ns, "t");
      writeRunText(value, line);
      run.append(value);
      next.insertBefore(run, child(next, ns, "endParaRPr") ?? null);
    }
    if (!paragraph) body.append(next);
  });
  paragraphs.slice(lines.length).forEach((paragraph) => paragraph.remove());
}

function availablePart(parts, directory, name) {
  for (let index = 1; index < 65536; index++) {
    const path = directory + "/" + name + index + ".xml";
    if (!(path in parts) && !(relationshipPart(path) in parts)) return path;
  }
  throw new Error("No available PowerPoint " + name + " part.");
}

function appendRelationship(root, target, type) {
  const ids = checkedRelationships(root);
  let index = 1;
  while (ids.has("rId" + index)) index++;
  const id = "rId" + index;
  const link = root.ownerDocument.createElementNS(RELATIONSHIPS, "Relationship");
  link.setAttribute("Id", id);
  link.setAttribute("Type", DOC_RELATIONSHIPS[0] + "/" + type);
  link.setAttribute("Target", "/" + target);
  root.append(link);
  return id;
}

function writeRelationships(parts, owner, entries) {
  const path = relationshipPart(owner);
  const root = parts[path] ? relationships(parts, path) : new DOMParser().parseFromString(
    `<Relationships xmlns="${RELATIONSHIPS}"/>`, "application/xml").documentElement;
  const ids = entries.map(([target, type]) => appendRelationship(root, target, type));
  parts[path] = serialize(root);
  return ids;
}

function register(parts, path, type) {
  const name = "[Content_Types].xml";
  const root = parseXml(parts[name], "Types", [CONTENT_TYPES]);
  const entry = root.ownerDocument.createElementNS(CONTENT_TYPES, "Override");
  entry.setAttribute("PartName", "/" + path);
  entry.setAttribute("ContentType", CONTENT_TYPE + type + "+xml");
  root.append(entry);
  parts[name] = serialize(root);
}

function ensureNotesMaster(parts, file, master) {
  if (master.path) return master.path;
  const path = availablePart(parts, "ppt/notesMasters", "notesMaster");
  parts[path] = encoder.encode(notesMasterTemplate(master.width, master.height));
  writeRelationships(parts, path, [[master.theme, "theme"]]);
  const [id] = writeRelationships(parts, file, [[path, "notesMaster"]]);
  const root = parseXml(parts[file], "presentation", [...PRESENTATION_NS]);
  const list = root.ownerDocument.createElementNS(root.namespaceURI, "p:notesMasterIdLst");
  const reference = root.ownerDocument.createElementNS(root.namespaceURI, "p:notesMasterId");
  reference.setAttributeNS(DOC_RELATIONSHIPS[0], "r:id", id);
  list.append(reference);
  const slideMasters = child(root, root.namespaceURI, "sldMasterIdLst");
  root.insertBefore(list, slideMasters ? slideMasters.nextElementSibling : root.firstElementChild);
  parts[file] = serialize(root);
  register(parts, path, "notesMaster");
  return path;
}

export function applyPresentationNotes(parts, presentation, edits) {
  let master = presentation.notesMaster;
  for (const slide of presentation.slides) {
    const note = slide.notes;
    if (!edits.has(note.key)) continue;
    const text = edits.get(note.key);
    if (text === note.text) continue;
    if (!note.editable || typeof text !== "string" || text.length > MAX_NOTES_TEXT
      || /[\u0000-\u0008\u000b-\u001f\uFFFE\uFFFF\p{Cs}]/u.test(text)) {
      throw new Error("Speaker notes contain unsupported formatting or characters.");
    }
    let path = note.path;
    if (!path) {
      master = { path: ensureNotesMaster(parts, presentation.file, master) };
      path = availablePart(parts, "ppt/notesSlides", "notesSlide");
      parts[path] = encoder.encode(NOTES_SLIDE_TEMPLATE);
      writeRelationships(parts, slide.path, [[path, "notesSlide"]]);
      writeRelationships(parts, path, [[slide.path, "slide"], [master.path, "notesMaster"]]);
      register(parts, path, "notesSlide");
    }
    const root = parseNotes(parts[path]);
    writeNoteText(root, text);
    parts[path] = serialize(root);
  }
}
