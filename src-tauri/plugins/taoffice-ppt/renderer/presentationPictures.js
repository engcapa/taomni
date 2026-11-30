import { CONTENT_TYPES, DOC_RELATIONSHIPS, checkedRelationships, internalTarget,
  parseXml, PRESENTATION_NS, relationshipPart, relationships } from "./presentationOpc.js";
import { openPresentation } from "./presentationPackage.js";
import { DRAWING_NS } from "./presentationNotesTemplate.js";
import { shapeIdentity, slideShapeFrames, slideShapeTree } from "./presentationTransforms.js";

const MAX_IMAGE_BYTES = 8 << 20;
const SOF_MARKERS = new Set([0xc0, 0xc1, 0xc2, 0xc3, 0xc5, 0xc6, 0xc7, 0xc9, 0xca, 0xcb, 0xcd, 0xce, 0xcf]);
const PNG_SIGNATURE = [137, 80, 78, 71, 13, 10, 26, 10];
const namespaces = [...PRESENTATION_NS];
const manifest = "[Content_Types].xml";

function inspectImage(bytes) {
  if (bytes.length < 24) return null;
  const data = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (PNG_SIGNATURE.every((value, index) => bytes[index] === value) && data.getUint32(12) === 0x49484452) {
    return { contentType: "image/png", width: data.getUint32(16), height: data.getUint32(20) };
  }
  if (data.getUint16(0) !== 0xffd8) return null;
  let offset = 2;
  while (offset + 8 < bytes.length && bytes[offset++] === 0xff) {
    while (bytes[offset] === 0xff) offset++;
    const marker = bytes[offset++];
    if (marker === 0xda || marker === 0xd9 || offset + 2 > bytes.length) break;
    const size = data.getUint16(offset);
    if (size < 2 || offset + size > bytes.length) break;
    if (SOF_MARKERS.has(marker) && size >= 8) {
      return { contentType: "image/jpeg", width: data.getUint16(offset + 5), height: data.getUint16(offset + 3) };
    }
    offset += size;
  }
  return null;
}

function encodeMedia(bytes) {
  const chunks = [];
  for (let i = 0; i < bytes.length; i += 8192) chunks.push(String.fromCharCode(...bytes.subarray(i, i + 8192)));
  return btoa(chunks.join(""));
}

export async function readSlidePicture(file) {
  if (!file.size || file.size > MAX_IMAGE_BYTES) throw new Error("Select a PNG or JPEG image of at most 8 MiB.");
  const bytes = new Uint8Array(await file.arrayBuffer());
  const image = inspectImage(bytes);
  if (!image?.width || !image.height || image.width * image.height > 32_000_000) {
    throw new Error("Select a valid PNG or JPEG image with at most 32 million pixels.");
  }
  const bitmap = await createImageBitmap(new Blob([bytes], { type: image.contentType }), { imageOrientation: "none" })
    .catch(() => { throw new Error("The image could not be decoded. Select another PNG or JPEG."); });
  bitmap.close();
  const name = file.name.replace(/[\u0000-\u001f\u007f]/gu, "").trim().slice(0, 128) || "Picture";
  return { ...image, name, mediaBase64: encodeMedia(bytes) };
}

function fail() {
  throw new Error("The picture could not be inserted without changing existing slide content.");
}

function contentTypes(parts) {
  const root = parseXml(parts[manifest], "Types", [CONTENT_TYPES]);
  const items = new Map();
  for (const entry of root.children) {
    if (entry.namespaceURI !== CONTENT_TYPES) fail();
    const key = entry.localName === "Default" ? entry.getAttribute("Extension") : entry.getAttribute("PartName");
    if (!key || items.has(key)) fail();
    items.set(key, entry.getAttribute("ContentType"));
  }
  return items;
}

function normalized(part) {
  for (const element of [part, ...part.getElementsByTagName("*")]) {
    if (DRAWING_NS.includes(element.namespaceURI) && element.localName === "t") continue;
    for (const text of element.childNodes) {
      if (text.nodeType === 3 && !text.textContent.trim()) text.textContent = "";
    }
    element.normalize();
  }
  return part;
}

function checkPictureLink(before, after, slide, picture, input) {
  const relationPath = relationshipPart(slide);
  const oldLinks = checkedRelationships(relationships(before.parts, relationPath));
  const links = checkedRelationships(relationships(after.parts, relationPath));
  const blip = DRAWING_NS.map((ns) => picture.getElementsByTagNameNS(ns, "blip")[0]).find(Boolean);
  const embed = DOC_RELATIONSHIPS.map((ns) => blip?.getAttributeNS(ns, "embed")).find(Boolean);
  const target = internalTarget(slide, links.get(embed), "image");
  if (!target?.startsWith("ppt/media/") || !after.parts[target] || encodeMedia(after.parts[target]) !== input.mediaBase64) fail();
  if ([...oldLinks].some(([id, link]) => !link.isEqualNode(links.get(id))) ||
    [...links.keys()].some((id) => id !== embed && !oldLinks.has(id))) fail();
  const added = Object.keys(after.parts).filter((part) => !before.parts[part]);
  const permitted = new Set([slide, relationPath, manifest]);
  if (added.some((part) => part !== target)
    || Object.keys(before.parts).some((part) => !permitted.has(part) && before.parts[part] !== after.parts[part])) fail();
  const type = contentTypes(after.parts);
  const oldType = contentTypes(before.parts);
  const extension = target.split(".").at(-1);
  if ((type.get("/" + target) ?? type.get(extension)) !== input.contentType
    || [...oldType].some(([key, value]) => type.get(key) !== value)
    || [...type].some(([key, value]) => !oldType.has(key)
      && ((key !== extension && key !== "/" + target) || value !== input.contentType))) fail();
}

export function checkedCanvasPictureInsertion(before, bytes, index, input) {
  const after = openPresentation(bytes, before.parts);
  const path = before.slides[index]?.path;
  if (!path || after.slides[index]?.path !== path || !after.editable) fail();
  const original = parseXml(before.parts[path], "sld", namespaces);
  const updated = parseXml(after.parts[path], "sld", namespaces);
  const ids = new Set(Array.from(original.getElementsByTagNameNS(original.namespaceURI, "cNvPr"),
    (element) => element.getAttribute("id")));
  const pictures = Array.from(slideShapeTree(updated)?.children ?? []).filter((shape) =>
    shape.namespaceURI === updated.namespaceURI && shape.localName === "pic"
    && !ids.has(shapeIdentity(shape)?.getAttribute("id")));
  if (pictures.length !== 1) fail();
  const shape = pictures[0];
  const id = shapeIdentity(shape)?.getAttribute("id");
  const frame = slideShapeFrames(updated, after).find((item) => item.id === id);
  if (!frame?.picture || !frame.move || !frame.resize || !/^\d{1,10}$/u.test(id) || Number(id) > 0xffffffff) fail();
  checkPictureLink(before, after, path, shape, input);
  shape.remove();
  if (!normalized(original).isEqualNode(normalized(updated))) fail();
  return { presentation: after, selection: path, shapeId: id };
}
