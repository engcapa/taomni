import { zipOfficeParts } from "../../../crates/taomni-plugin-api/frontend/officeArchive.js";
import { MAX_OFFICE_BYTES } from "../../../crates/taomni-plugin-api/frontend/taofficeLimits.ts";
import { unzipSync } from "fflate";
import { patchSlideText, slideParagraphs } from "./slideText.js";
import { applyPresentationNotes, readPresentationNotes } from "./presentationNotes.js";
import { applySlideOrder, slideIdList, slideRelationshipId, SLIDE_ORDER_EDIT } from "./presentationOrder.js";
import { patchPictureLayers, pictureLayerKey } from "./presentationLayers.js";
import { changeSlideTransition, readSlideTransition, slideTransitionKey } from "./presentationTransitions.js";
import { patchSlideFrames } from "./presentationTransforms.js";
import { changeSlideVisibility, slideHiddenKey } from "./presentationVisibility.js";
import { applySlideLayout, slideLayoutKey, slideLayouts } from "./presentationLayouts.js";
import { patchSlideConnectors, slideConnectorKey } from "./presentationConnections.js";
import { hideAnimatedShapes, patchSlideAnimations, slideAnimationKey } from "./presentationAnimations.js";
import {
  checkedRelationships, CONTENT_TYPES, decoder, encoder, internalTarget,
  invalidPackage, MAX_XML_BYTES, parseXml, PRESENTATION_NS, relationshipOwner, relationshipPart, relationships, targetPath,
} from "./presentationOpc.js";

export const MAX_PRESENTATION_BYTES = MAX_OFFICE_BYTES;
export const MAX_SLIDES = 300;
const MAX_COPY_BYTES = MAX_OFFICE_BYTES;
const MAX_EXPANDED_BYTES = 96 * 1024 * 1024;
const MAX_PARTS = 4096;
const PRES_KIND = "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml";

const MACRO_KIND = "application/vnd.ms-powerpoint.presentation.macroEnabled.main+xml";

function archive(parts, level) {
  return zipOfficeParts(parts, level);
}

function loadParts(bytes) {
  if (bytes.length < 22) throw invalidPackage();
  if (bytes.length > MAX_PRESENTATION_BYTES) throw new Error("PowerPoint preview is limited to 512 MiB.");
  let expanded = 0;
  const names = new Set();
  return unzipSync(bytes, {
    filter(part) {
      const path = part.name.replace(/\/$/u, "");
      if (/[:\\\u0000-\u001f]/u.test(path) || path.split("/").some((segment) => !segment
        || [".", "..", "__proto__", "constructor", "prototype"].includes(segment))) throw invalidPackage();
      if (names.has(path)) throw invalidPackage();
      names.add(path);
      expanded += part.originalSize;
      if (expanded > MAX_EXPANDED_BYTES + bytes.length || names.size > MAX_PARTS
        || (part.compression === 0 && part.size !== part.originalSize)
        || (/\.(?:xml|rels)$/iu.test(path) && part.originalSize > MAX_XML_BYTES)) {
        throw new Error("The unpacked presentation exceeds the preview limits.");
      }
      return !part.name.endsWith("/");
    },
  });
}

function presentationSlides(parts, file, root) {
  const namespace = root.namespaceURI;
  const list = slideIdList(root);
  const ids = Array.from(list?.children ?? [], (element) => {
    if (element.namespaceURI !== namespace || element.localName !== "sldId") throw invalidPackage();
    return slideRelationshipId(element);
  });
  if (!ids.length || ids.length > MAX_SLIDES) throw new Error("PowerPoint preview supports presentations with 1–300 slides.");
  if (new Set(ids).size !== ids.length || ids.some((id) => !id)) throw invalidPackage();
  const seen = new Set();
  const links = checkedRelationships(relationships(parts, relationshipPart(file)));
  return ids.map((id, index) => {
    const path = internalTarget(file, links.get(id), "slide");
    if (!path || !parts[path]?.length || seen.has(path)) throw invalidPackage();
    seen.add(path);
    const xml = decoder.decode(parts[path]);
    const { paragraphs, visible } = slideParagraphs(xml);
    const transition = readSlideTransition(xml);
    return { path, relationshipId: id, xml, visible, transition: transition.value, hidden: transition.hidden,
      paragraphs: paragraphs.map((paragraph) => ({ ...paragraph, id: index + "/" + paragraph.index })) };
  });
}

export function openPresentation(bytes, sharedParts) {
  const parts = loadParts(bytes);
  if (sharedParts) {
    for (const [path, bytes] of Object.entries(parts)) {
      const base = sharedParts[path];
      if (base?.length === bytes.length && bytes.every((value, index) => value === base[index])) parts[path] = base;
    }
  }
  const contentTypes = parseXml(parts["[Content_Types].xml"], "Types", [CONTENT_TYPES]);
  const rootLinks = checkedRelationships(relationships(parts, "_rels/.rels"));
  const file = [...rootLinks.values()].map((link) => internalTarget("", link, "officeDocument")).find(Boolean);
  const type = Array.from(contentTypes.children).find((element) => element.namespaceURI === CONTENT_TYPES
    && element.localName === "Override" && element.getAttribute("PartName") === "/" + file)?.getAttribute("ContentType");
  const macroEnabled = type === MACRO_KIND
    || Object.keys(parts).some(path => path.toLowerCase().endsWith("/vbaproject.bin"));
  if (!file || (type !== PRES_KIND && type !== MACRO_KIND)) throw invalidPackage();
  const root = parseXml(parts[file], "presentation", [...PRESENTATION_NS]);
  const slides = presentationSlides(parts, file, root);
  const { master, notes } = readPresentationNotes(parts, file, slides);
  const hasSignature = Object.keys(parts).some((name) => name.toLowerCase().startsWith("_xmlsignatures/"))
    || Array.from(contentTypes.children).some((node) => (node.getAttribute("ContentType") ?? "").includes("digital-signature"));
  const protectedPresentation = Array.from(root.children).some((node) => node.localName === "modifyVerifier");
  const size = Array.from(root.children).find((node) => node.namespaceURI === root.namespaceURI && node.localName === "sldSz");
  const width = Number(size?.getAttribute("cx"));
  const height = Number(size?.getAttribute("cy"));
  const aspect = width > 0 && height > 0 ? width / height : 16 / 9;
  if (!Number.isFinite(aspect) || aspect > 8 || aspect < 1 / 8) throw invalidPackage();
  return {
    bytes: sharedParts ? null : bytes, parts, file, notesMaster: master,
    slides: slides.map((slide, index) => ({ ...slide, notes: notes[index] })),
    width: Math.round(1440 * Math.min(1, aspect)),
    height: Math.round(1440 / Math.max(1, aspect)),
    editable: !macroEnabled && !hasSignature && !protectedPresentation,
    widthEmu: width > 0 ? width : 12192000,
    heightEmu: height > 0 ? height : 6858000,
    canReorder: !macroEnabled && !hasSignature && !protectedPresentation && !root.getElementsByTagNameNS("*", "sectionLst").length,
  };
}

function changedParts(presentation, edits, { writeTiming = false, playback } = {}) {
  const parts = { ...presentation.parts };
  applySlideOrder(parts, presentation, edits.get(SLIDE_ORDER_EDIT));
  let layouts;
  for (const slide of presentation.slides) {
    let xml = patchSlideText(slide.xml, slide.paragraphs, edits);
    xml = patchSlideFrames(xml, slide, presentation, edits);
    xml = patchPictureLayers(xml, edits.get(pictureLayerKey(slide.path)));
    xml = patchSlideConnectors(xml, presentation, edits.get(slideConnectorKey(slide.path)));
    const transition = writeTiming && edits.get(slideTransitionKey(slide.path));
    if (transition) xml = changeSlideTransition(xml, transition);
    const hidden = edits.get(slideHiddenKey(slide.path));
    if (writeTiming && hidden !== undefined && hidden !== slide.hidden) xml = changeSlideVisibility(xml, hidden);
    if (writeTiming) xml = patchSlideAnimations(xml, presentation, edits.get(slideAnimationKey(slide.path)));
    if (playback?.path === slide.path) xml = hideAnimatedShapes(xml, playback.hidden);
    if (xml !== slide.xml) parts[slide.path] = encoder.encode(xml);
    const layout = edits.get(slideLayoutKey(slide.path));
    if (layout) applySlideLayout(parts, slide.path, layout, layouts ??= slideLayouts(presentation));
  }
  return parts;
}

export function presentationPreviewBytes(presentation, edits, playback) {
  const parts = changedParts(presentation, edits, { playback });
  for (const file of Object.keys(parts)) {
    if (!file.toLowerCase().endsWith(".rels")) continue;
    const root = relationships(parts, file);
    let changed = false;
    for (const link of checkedRelationships(root).values()) {
      const safe = targetPath(relationshipOwner(file), link.getAttribute("Target"), link.getAttribute("TargetMode"));
      if (safe) continue;
      link.remove();
      changed = true;
    }
    if (changed) parts[file] = encoder.encode(new XMLSerializer().serializeToString(root));
  }
  return archive(parts, 0);
}

export function savePresentationCopy(presentation, edits) {
  if (!edits.size && presentation.bytes) return presentation.bytes;
  if (!presentation.editable) throw new Error("This presentation is read-only.");
  const parts = changedParts(presentation, edits, { writeTiming: true });
  applyPresentationNotes(parts, presentation, edits);
  const output = archive(parts, 6);
  if (output.length > MAX_COPY_BYTES) throw new Error("The presentation copy exceeds 512 MiB.");
  return output;
}
