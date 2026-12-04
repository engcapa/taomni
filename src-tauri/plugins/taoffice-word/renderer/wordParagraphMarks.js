import { wordFormatting } from "./wordFormatting.js";
import { wordRangeBoundary, wordRunLength, wordRunText, wordReviewElement, setWordReviewAttribute } from "./wordReviewRange.js";
import { distributeText } from "./wordTextChanges.js";
import { editableParagraphs, validWordTextBoundary } from "./wordXml.js";
import { validWordColor, validWordFont, validWordFontSize, wordRunTypography, wordThemeFonts, WORD_FONT_SLOTS } from "./wordTypography.js";

const MARKS = {
  bold: ["b", "bCs"],
  italic: ["i", "iCs"],
  underline: ["u"],
  strike: ["strike"],
};
const TYPOGRAPHY = { fontFamily: ["rFonts"], fontSizePt: ["sz", "szCs"], color: ["color"] };
const DEFAULT_TYPOGRAPHY = { fontFamily: "Calibri", fontSizePt: 11, color: "auto" };
const RUN_PROPERTIES = ["rStyle", "rFonts", "b", "bCs", "i", "iCs", "caps", "smallCaps", "strike", "dstrike",
  "outline", "shadow", "emboss", "imprint", "noProof", "snapToGrid", "vanish", "webHidden", "color", "spacing",
  "w", "kern", "position", "sz", "szCs", "highlight", "u", "effect", "bdr", "shd", "fitText", "vertAlign",
  "rtl", "cs", "em", "lang", "eastAsianLayout", "specVanish", "oMath", "rPrChange"];

export function wordStyleCatalog(bytes, model, parts) {
  const { ns, child, children, attr } = model;
  const root = bytes && new DOMParser().parseFromString(new TextDecoder().decode(bytes), "application/xml").documentElement;
  const styles = new Map(children(root).filter((node) => node.localName === "style")
    .map((node) => [attr(node, "styleId"), node]));
  const defaults = child(child(child(root, "docDefaults"), "rPrDefault"), "rPr");
  const normal = [...styles].find(([, node]) => attr(node, "type") === "paragraph"
    && ["true", "1", "on"].includes(attr(node, "default")))?.[0] ?? "";
  const paragraphStyles = [...styles].filter(([, node]) => node.namespaceURI === ns && attr(node, "type") === "paragraph")
    .map(([id]) => id);

  function styleProperties(id, name) {
    const visited = new Set();
    const properties = [];
    while (id && styles.has(id) && !visited.has(id)) {
      visited.add(id);
      const node = styles.get(id);
      const definition = child(node, name);
      if (definition) properties.unshift(definition);
      id = attr(child(node, "basedOn"), "val");
    }
    return properties;
  }
  const styleNames = new Map(paragraphStyles.map(id => [id, attr(child(styles.get(id), "name"), "val") ?? id]));
  return { defaults, normal, paragraphStyles, styleNames, styleProperties, theme: wordThemeFonts(parts),
    paragraphDefaults: child(child(child(root, "docDefaults"), "pPrDefault"), "pPr") };
}

export function wordParagraphStyleId(model, catalog, index) {
  return model.attr(model.child(model.child(model.nodes[index], "pPr"), "pStyle"), "val") ?? catalog.normal;
}

export function wordParagraphAlignment(model, catalog, index) {
  const { child, attr } = model;
  const styleId = wordParagraphStyleId(model, catalog, index);
  const direct = child(model.nodes[index], "pPr");
  const chain = [catalog.paragraphDefaults, ...catalog.styleProperties(styleId, "pPr"), direct];
  const latest = (name) => chain.findLast((element) => child(element, name));
  const value = attr(child(latest("jc"), "jc"), "val");
  const bidi = child(latest("bidi"), "bidi");
  const rtl = !!bidi && onValue(bidi, attr, "none");
  if (!value || value === "start") return rtl ? "right" : "left";
  if (value === "end") return rtl ? "left" : "right";
  return value;
}

function onValue(node, attr, offValue) {
  return !["0", "false", "off", offValue].includes(attr(node, "val"));
}

function marksForRun(model, catalog, paragraphStyle, run, text) {
  const { child, attr } = model;
  const properties = child(run, "rPr");
  const chain = [...catalog.styleProperties(paragraphStyle, "rPr"),
    ...catalog.styleProperties(attr(child(properties, "rStyle"), "val"), "rPr")];
  const flags = Object.fromEntries(Object.entries(MARKS).map(([mark, [name]]) => {
    const initial = child(catalog.defaults, name);
    let enabled = !!initial && onValue(initial, attr, "none");
    for (const style of chain) {
      const value = child(style, name);
      if (!value) continue;
      if (mark === "underline") enabled = onValue(value, attr, "none");
      else if (onValue(value, attr, "none")) enabled = !enabled;
    }
    const direct = child(properties, name);
    return [mark, direct ? onValue(direct, attr, "none") : enabled];
  }));
  const typography = wordRunTypography(model, catalog.theme, [catalog.defaults, ...chain, properties], text);
  return { ...flags, ...typography };
}

export function wordStylePreview(model, catalog, styleId, name) {
  return marksForRun(model, catalog, styleId, null, name);
}

function paragraphRuns(model, index) {
  return model.children(model.nodes[index]).filter((node) => node.localName === "r");
}

export function wordMarkedRuns(model, catalog, paragraph, value) {
  if (paragraph.revisions) return [];
  const style = wordParagraphStyleId(model, catalog, paragraph.index);
  const spans = distributeText(paragraph.spans, paragraph.text, value);
  let spanIndex = 0;
  return paragraphRuns(model, paragraph.index).flatMap((run) => {
    const count = wordRunText(model, run).length;
    const text = spans.slice(spanIndex, spanIndex + count).join("");
    spanIndex += count;
    return text ? [{ text, marks: marksForRun(model, catalog, style, run, text) }] : [];
  });
}

export function wordSelectedMark(docx, model, catalog, edits, { index, start, end }, mark) {
  const paragraph = docx.paragraphs.find((item) => item.index === index);
  if (!paragraph || paragraph.revisions || !(end > start)) return null;
  const value = edits.get(paragraph.id) ?? paragraph.text;
  if (!validWordTextBoundary(value, start) || !validWordTextBoundary(value, end)) return null;
  let offset = 0;
  const selected = new Set();
  for (const run of wordMarkedRuns(model, catalog, paragraph, value)) {
    if (offset < end && start < offset + run.text.length) selected.add(run.marks[mark] ?? DEFAULT_TYPOGRAPHY[mark]);
    offset += run.text.length;
  }
  return selected.size > 1 ? "mixed" : selected.values().next().value ?? null;
}

function insertProperty(model, parent, name, order) {
  const found = model.child(parent, name);
  if (found) return found;
  const node = wordReviewElement(model, parent.ownerDocument, name);
  const index = order.indexOf(name);
  const next = model.children(parent).find((property) => order.indexOf(property.localName) > index);
  parent.insertBefore(node, next ?? null);
  return node;
}

function updateRunProperty(model, properties, mark, value) {
  const names = MARKS[mark] ?? TYPOGRAPHY[mark];
  for (const name of names) {
    const property = insertProperty(model, properties, name, RUN_PROPERTIES);
    if (mark === "fontFamily") {
      for (const [slot, theme] of WORD_FONT_SLOTS) {
        property.removeAttributeNS(model.ns, theme);
        setWordReviewAttribute(model, property, slot, value);
      }
    } else if (mark === "fontSizePt") {
      setWordReviewAttribute(model, property, "val", value * 2);
    } else if (mark === "color") {
      for (const attribute of [...property.attributes]) property.removeAttributeNode(attribute);
      setWordReviewAttribute(model, property, "val", value === "auto" ? "auto" : value.slice(1).toUpperCase());
    } else {
      const bool = mark === "underline" ? value ? "single" : "none" : value ? "1" : "0";
      for (const attribute of [...property.attributes]) property.removeAttributeNode(attribute);
      setWordReviewAttribute(model, property, "val", bool);
    }
  }
}

export function patchWordParagraphMarks(xml, operation) {
  const { index, start, end, mark, enabled, value, styleId } = operation;
  const paragraph = editableParagraphs(xml).find((item) => item.index === index);
  if (!paragraph || paragraph.revisions) return null;
  const model = wordFormatting(xml);
  const node = model.nodes[index];
  if (typeof styleId === "string") {
    let properties = model.child(node, "pPr");
    if (!properties && !styleId) return null;
    if (!properties) {
      properties = wordReviewElement(model, node.ownerDocument, "pPr");
      node.prepend(properties);
    }
    const style = model.child(properties, "pStyle");
    if ((model.attr(style, "val") ?? "") === styleId) return null;
    if (styleId) setWordReviewAttribute(model, insertProperty(model, properties, "pStyle", ["pStyle"]), "val", styleId);
    else style?.remove();
    const written = model.child(properties, "pStyle");
    if (written && written !== properties.firstElementChild) properties.prepend(written);
  } else {
    const validMark = Object.hasOwn(MARKS, mark) && typeof enabled === "boolean";
    const validTypography = mark === "fontFamily" && validWordFont(value)
      || mark === "fontSizePt" && validWordFontSize(value)
      || mark === "color" && validWordColor(value);
    if ((!validMark && !validTypography) || !(end > start)
      || !validWordTextBoundary(paragraph.text, start) || !validWordTextBoundary(paragraph.text, end)) return null;
    const runs = paragraphRuns(model, index);
    let offset = 0;
    for (const run of runs) {
      const length = wordRunLength(model, run);
      if (offset < end && start < offset + length && Array.from(run.children)
        .some((child) => child.namespaceURI !== model.ns || !["t", "rPr"].includes(child.localName))) return null;
      offset += length;
    }
    // Split the right side first so both boundaries stay in the original UTF-16 coordinate space.
    const stop = wordRangeBoundary(model, node, end, "end");
    const first = wordRangeBoundary(model, node, start, "start");
    for (let run = first; run && run !== stop; run = run.nextSibling) {
      if (run.namespaceURI !== model.ns || run.localName !== "r" || !wordRunLength(model, run)) continue;
      let properties = model.child(run, "rPr");
      if (!properties) {
        properties = wordReviewElement(model, run.ownerDocument, "rPr");
        run.prepend(properties);
      }
      updateRunProperty(model, properties, mark, validMark ? enabled : value);
    }
  }
  return xml.slice(0, paragraph.start) + new XMLSerializer().serializeToString(node) + xml.slice(paragraph.end);
}
