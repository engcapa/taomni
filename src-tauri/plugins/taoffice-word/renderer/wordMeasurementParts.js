// Only the pagination worker uses these parts. The editor, previews, saves and
// drafts all keep the source pictures. DrawingML supplies its size in EMUs.
import { wordImageRelationships } from "./wordPictures.js";

const bytes = base64 => Uint8Array.from(atob(base64), character => character.charCodeAt(0));
const png = bytes("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR42mNgAAIAAAUAAen63NgAAAAASUVORK5CYII=");
const jpeg = bytes("/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/wAALCAABAAEBAREA/8QAFAABAAAAAAAAAAAAAAAAAAAACP/EABQQAQAAAAAAAAAAAAAAAAAAAAD/2gAIAQEAAD8AP7//2Q==");
const relNamespaces = new Set(["http://schemas.openxmlformats.org/officeDocument/2006/relationships",
  "http://purl.oclc.org/ooxml/officeDocument/relationships"]);
const drawingNamespaces = new Set(["http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing",
  "http://purl.oclc.org/ooxml/drawingml/wordprocessingDrawing"]);
const bodyPart = "word/document.xml";

function hasDrawingExtent(node) {
  if (node.localName !== "blip") return false;
  for (let parent = node.parentElement; parent; parent = parent.parentElement) {
    if (!drawingNamespaces.has(parent.namespaceURI) || !["inline", "anchor"].includes(parent.localName)) continue;
    const extent = Array.from(parent.children).find(child => child.localName === "extent" && child.namespaceURI === parent.namespaceURI);
    return Number(extent?.getAttribute("cx")) > 0 && Number(extent?.getAttribute("cy")) > 0;
  }
  return false;
}

export function wordMeasurementParts(parts) {
  const large = new Set(Object.keys(parts).filter(path => /\.(?:png|jpe?g)$/iu.test(path) && parts[path].length >= 1024 * 1024));
  if (!large.size) return parts;
  // The same image can be used by a header, a chart or a VML fallback whose
  // layout requires its intrinsic size. Only optimize verified body drawings.
  for (const name of Object.keys(parts)) {
    const owner = name.match(/^(.*\/)?_rels\/([^/]*)\.rels$/u);
    if (!owner) continue;
    const part = (owner[1] ?? "") + owner[2];
    if (part === bodyPart) continue;
    for (const path of wordImageRelationships(parts, part).values()) large.delete(path);
  }
  if (!large.size) return parts;
  const paths = wordImageRelationships(parts, bodyPart);
  const seen = new Set();
  const xml = new DOMParser().parseFromString(new TextDecoder().decode(parts[bodyPart]), "application/xml");
  for (const node of xml.getElementsByTagName("*")) {
    for (const attr of node.attributes) {
      if (!relNamespaces.has(attr.namespaceURI)) continue;
      const path = paths.get(attr.value);
      if (!large.has(path)) continue;
      if (attr.localName === "embed" && hasDrawingExtent(node)) seen.add(path);
      else large.delete(path);
    }
  }
  const replacements = [...seen].filter(path => large.has(path)).map(path => [path, /\.png$/iu.test(path) ? png : jpeg]);
  return replacements.length ? { ...parts, ...Object.fromEntries(replacements) } : parts;
}
