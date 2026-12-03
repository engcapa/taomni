import { wordMetafileSvg } from "./wordMetafile.js";
import { distributeText } from "./wordTextChanges.js";

const officeRelationships = [
  "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
  "http://purl.oclc.org/ooxml/officeDocument/relationships",
];
const mediaTypes = { png: "png", jpeg: "jpeg", jpg: "jpeg", gif: "gif", bmp: "bmp", webp: "webp", svg: "svg+xml" };
const emusPerPixel = 9525;
const markupCompatibility = "http://schemas.openxmlformats.org/markup-compatibility/2006";

function vmlSize(shape, property) {
  if (shape?.localName !== "shape") return undefined;
  const css = (shape.getAttribute("style") || "").split(";").map(entry => entry.split(":"))
    .find(([key]) => key.trim().toLowerCase() === property)?.[1]?.trim();
  const match = css?.match(/^(\d+(?:\.\d+)?)(pt|in|cm|mm|pc|px)$/iu);
  return match ? Number(match[1]) * ({ pt: 96 / 72, in: 96, cm: 96 / 2.54, mm: 96 / 25.4, pc: 16, px: 1 }[match[2].toLowerCase()]) : undefined;
}


export function wordImageRelationships(parts, part) {
  const slash = part.lastIndexOf("/") + 1;
  const bytes = parts[part.slice(0, slash) + "_rels/" + part.slice(slash) + ".rels"];
  const paths = new Map();
  if (!bytes) return paths;
  const root = new DOMParser().parseFromString(new TextDecoder().decode(bytes), "application/xml").documentElement;
  for (const link of root.children) {
    const target = link.getAttribute("Target");
    if (link.getAttribute("TargetMode") === "External" || !officeRelationships.some(ns => link.getAttribute("Type") === ns + "/image")
      || !target || /[:\\?#]/u.test(target) || target.startsWith("//")) continue;
    try {
      const encoded = new URL(target, "https://package.invalid/" + part).pathname.slice(1);
      const path = Object.hasOwn(parts, encoded) ? encoded : decodeURIComponent(encoded);
      if (Object.hasOwn(parts, path)) paths.set(link.getAttribute("Id"), path);
    } catch { /* An invalid package target has no local image. */ }
  }
  return paths;
}

function imageSource(bytes, path, width, height, urls) {
  const ext = path.split(".").at(-1).toLowerCase();
  if (ext === "wmf" || ext === "emf") {
    const svg = wordMetafileSvg(bytes, ext, width, height);
    return svg && "data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg);
  }
  if (!Object.hasOwn(mediaTypes, ext)) return null;
  if (urls && bytes.length >= 256 * 1024) {
    const url = URL.createObjectURL(new Blob([bytes], { type: "image/" + mediaTypes[ext] }));
    urls.push(url);
    return url;
  }
  let binary = "";
  for (let offset = 0; offset < bytes.length; offset += 8192) {
    binary += String.fromCharCode(...bytes.subarray(offset, offset + 8192));
  }
  return "data:image/" + mediaTypes[ext] + ";base64," + btoa(binary);
}

export function wordPreviewImageLoader(parts, originalLoad) {
  const relationships = new Map();
  const sources = new Map();
  return (id, part) => {
    const owner = part?.path ?? "word/document.xml";
    if (!relationships.has(owner)) relationships.set(owner, wordImageRelationships(parts, owner));
    const path = relationships.get(owner).get(id);
    if (path && /\.(?:emf|wmf)$/iu.test(path)) {
      if (!sources.has(path)) sources.set(path, imageSource(parts[path], path));
      if (sources.get(path)) return Promise.resolve(sources.get(path));
    }
    return originalLoad(id, part);
  };
}

function reference(node, key) {
  return officeRelationships.map(ns => node?.getAttributeNS(ns, key)).find(Boolean);
}

function anchoredStyle(frame) {
  if (frame?.localName !== "anchor") return {};
  const axis = (name) => Array.from(frame.children).find(child => child.localName === name);
  const horizontal = axis("positionH");
  const vertical = axis("positionV");
  const offset = (node) => {
    const value = Array.from(node?.children ?? []).find(child => child.localName === "posOffset")?.textContent;
    return value && Number.isFinite(Number(value)) ? Number(value) / emusPerPixel + "px" : undefined;
  };
  if (["column", "character"].includes(horizontal?.getAttribute("relativeFrom"))
    && ["paragraph", "line"].includes(vertical?.getAttribute("relativeFrom"))
    && (axis("wrapNone") || axis("wrapThrough") && frame.getAttribute("behindDoc") === "1")) {
    return { position: "absolute", left: offset(horizontal), top: offset(vertical),
      zIndex: frame.getAttribute("behindDoc") === "1" ? "-1" : "1", pointerEvents: "none" };
  }
  return {};
}

function dimension(value) {
  const pixels = Number(value) / emusPerPixel;
  return pixels > 0 && Number.isFinite(pixels) ? pixels : undefined;
}

// Picture references belong to the containing part. Record the adjacent text
// spans so editing an earlier run also moves its following inline picture.
export function wordBodyPictures(model, parts, part = "word/document.xml", urls) {
  const paths = wordImageRelationships(parts, part);
  const sources = new Map();
  const byParagraph = new Map();
  if (!paths.size) return byParagraph;
  for (const [index, paragraph] of model.nodes.entries()) {
    let spans = 0;
    let offset = 0;
    const pictures = [];
    let objectIndex = -1;
    const selectedBranches = new Map();
    for (const node of paragraph.getElementsByTagName("*")) {
      if (node.namespaceURI === model.ns && ["drawing", "pict"].includes(node.localName)
        && node.parentElement?.localName === "r" && node.parentElement.parentElement === paragraph) objectIndex++;
      if (node.localName === "t" && node.namespaceURI === model.ns) {
        spans++;
        offset += node.textContent.length;
        continue;
      }
      if (node.localName !== "blip" && node.localName !== "imagedata") continue;
      const path = paths.get(reference(node, node.localName === "blip" ? "embed" : "id"));
      if (!path) continue;
      let frame = node.parentElement;
      while (frame && !["inline", "anchor", "shape"].includes(frame.localName)) frame = frame.parentElement;
      let branch = node;
      while (branch && branch !== paragraph && !(branch.parentElement?.namespaceURI === markupCompatibility
        && branch.parentElement.localName === "AlternateContent")) branch = branch.parentElement;
      const alternate = branch && branch !== paragraph ? branch.parentElement : null;
      if (alternate && selectedBranches.has(alternate) && selectedBranches.get(alternate) !== branch) continue;
      const extent = frame && Array.from(frame.children).find(child => child.localName === "extent");
      const width = dimension(extent?.getAttribute("cx")) ?? vmlSize(frame, "width");
      const height = dimension(extent?.getAttribute("cy")) ?? vmlSize(frame, "height");
      if (!sources.has(path)) sources.set(path, imageSource(parts[path], path, width, height, urls));
      const src = sources.get(path);
      if (!src) continue;
      if (alternate) selectedBranches.set(alternate, branch);
      const properties = frame && Array.from(frame.children).find(child => child.localName === "docPr");
      pictures.push({ path, src, objectIndex, offset, spans, width, height, style: anchoredStyle(frame),
        alt: properties?.getAttribute("descr") || properties?.getAttribute("name") || path.split("/").at(-1) });
    }
    if (pictures.length) byParagraph.set(index, pictures);
  }
  return byParagraph;
}

export function editedPictureOffsets(pictures, paragraph, value) {
  if (!pictures?.length || value === paragraph.text) return pictures;
  const texts = distributeText(paragraph.spans, paragraph.text, value);
  const offsets = [0];
  for (const text of texts) offsets.push(offsets.at(-1) + text.length);
  return pictures.map(picture => ({ ...picture, offset: offsets[picture.spans] ?? value.length }));
}

export function insertWordPictures(editor, pictures) {
  if (!pictures?.length) return;
  const owner = editor.ownerDocument;
  const walker = owner.createTreeWalker(editor, owner.defaultView.NodeFilter.SHOW_TEXT);
  const nodes = [];
  let end = 0;
  while (walker.nextNode()) {
    const node = walker.currentNode;
    nodes.push({ node, start: end, end: end + node.length });
    end += node.length;
  }
  // Insert backwards so offsets in each original text node remain valid.
  for (const picture of [...pictures].reverse()) {
    const img = owner.createElement("img");
    img.src = picture.src;
    img.dataset.wordObject = String(picture.objectIndex);
    img.dataset.wordPicturePath = picture.path;
    img.alt = picture.alt;
    img.draggable = false;
    img.className = "taoffice-word-picture";
    Object.assign(img.style, picture.style);
    if (picture.width) img.style.width = picture.width + "px";
    if (picture.height) img.style.height = picture.height + "px";
    const point = nodes.find(({ end }) => picture.offset <= end);
    if (point) point.node.splitText(picture.offset - point.start).before(img);
    else editor.prepend(img);
  }
}
