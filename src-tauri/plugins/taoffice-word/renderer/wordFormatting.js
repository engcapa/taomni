const POINTS_PER_INCH = 72;
const TWIPS_PER_POINT = 20;
export const TWIPS_PER_INCH = POINTS_PER_INCH * TWIPS_PER_POINT;
export const INDENT_STEP = 360;
export const MAX_PARAGRAPH_INDENT = 2880;
export const WORD_LINE_SPACING = [240, 360, 480];
export const WORD_ALIGNMENT = ["left", "center", "right", "both"];

export function wordFormatting(xml) {
  const root = new DOMParser().parseFromString(xml, "application/xml").documentElement;
  const ns = root.namespaceURI;
  const children = (node) => Array.from(node?.children ?? []).filter((element) => element.namespaceURI === ns);
  const child = (node, local) => children(node).find((element) => element.localName === local);
  const attr = (node, local) => node?.getAttributeNS(ns, local);
  const body = child(root, "body");
  const nodes = Array.from(root.getElementsByTagNameNS(ns, "p"));
  const positions = new Map(nodes.map((node, index) => [node, index]));
  const sections = [];
  const sectionLookup = new Map();
  let first = 0;
  for (const block of children(body)) {
    if (block.localName !== "p") continue;
    const section = child(child(block, "pPr"), "sectPr");
    if (!section) continue;
    const end = positions.get(block);
    if (end < first) continue;
    for (const node of nodes.slice(first, end + 1)) sectionLookup.set(node, sections.length);
    sections.push(section);
    first = end + 1;
  }
  for (const node of nodes.slice(first)) sectionLookup.set(node, sections.length);
  sections.push(child(body, "sectPr"));
  return { root, ns, body, children, child, attr, nodes, sections, sectionLookup };
}

export function twips(value, fallback, minimum, maximum) {
  const match = value?.match(/^([+-]?\d+(?:\.\d+)?)(mm|cm|in|pt|pc|pi)?$/u);
  if (!match) return fallback;
  const units = { mm: TWIPS_PER_INCH / 25.4, cm: TWIPS_PER_INCH / 2.54, in: TWIPS_PER_INCH,
    pt: TWIPS_PER_POINT, pc: 12 * TWIPS_PER_POINT, pi: 12 * TWIPS_PER_POINT };
  const number = Math.round(Number(match[1]) * (units[match[2]] ?? 1));
  return Number.isFinite(number) && number >= minimum && number <= maximum ? number : fallback;
}

export function sectionPaper(model, index, orientation) {
  const { child, attr, sections } = model;
  const section = sections[index] ?? sections.at(-1);
  const size = child(section, "pgSz");
  const margin = child(section, "pgMar");
  const maximum = 22 * TWIPS_PER_INCH;
  const width = twips(attr(size, "w"), 12240, 1, maximum);
  const height = twips(attr(size, "h"), 15840, 1, maximum);
  const base = attr(size, "orient") === "landscape" || width > height ? "landscape" : "portrait";
  const actual = orientation ?? base;
  const swap = actual !== base && width !== height;
  return { base, orientation: actual, width: swap ? height : width, height: swap ? width : height, margin,
    startType: attr(child(section, "type"), "val") };
}

export function wordSectionStartsPage(previous, next) {
  return next.startType !== "continuous" || previous.width !== next.width || previous.height !== next.height
    || previous.orientation !== next.orientation;
}

export function wordSectionNeedsBlankPage(startType, nextPage) {
  return startType === "oddPage" && nextPage % 2 === 0
    || startType === "evenPage" && nextPage % 2 === 1;
}

export function paragraphFormatting(model, index) {
  const { child, attr, nodes, sectionLookup } = model;
  const node = nodes[index];
  const properties = child(node, "pPr");
  const spacing = child(properties, "spacing");
  const indentation = child(properties, "ind");
  const start = attr(indentation, "start");
  const left = attr(indentation, "left");
  return {
    section: sectionLookup.get(node),
    line: attr(spacing, "lineRule") && attr(spacing, "lineRule") !== "auto"
      ? null : twips(attr(spacing, "line"), null, 1, 14400),
    indent: twips(start ?? left, 0, -MAX_PARAGRAPH_INDENT, MAX_PARAGRAPH_INDENT),
    indentAttribute: start == null ? "left" : "start",
    properties,
  };
}

export function orientationKey(section) { return `layout/section/${section}`; }
export function spacingKey(paragraph) { return `layout/line/${paragraph}`; }
export function indentKey(paragraph) { return `layout/indent/${paragraph}`; }
export function alignmentKey(paragraph) { return `layout/align/${paragraph}`; }

function ensureChild(model, parent, name, order) {
  const { ns, root, children, child } = model;
  const existing = child(parent, name);
  if (existing) return existing;
  const node = root.ownerDocument.createElementNS(ns, (root.prefix || "w") + ":" + name);
  const index = order.indexOf(name);
  const next = children(parent).find((candidate) => order.indexOf(candidate.localName) > index);
  parent.insertBefore(node, next ?? null);
  return node;
}

const SECTION_ORDER = [
  "headerReference", "footerReference", "footnotePr", "endnotePr", "type", "pgSz", "pgMar", "paperSrc",
  "pgBorders", "lnNumType", "pgNumType", "cols", "formProt", "vAlign", "noEndnote", "titlePg",
  "textDirection", "bidi", "rtlGutter", "docGrid", "printerSettings", "sectPrChange",
];
const PARAGRAPH_ORDER = [
  "pStyle", "keepNext", "keepLines", "pageBreakBefore", "framePr", "widowControl", "numPr", "suppressLineNumbers",
  "pBdr", "shd", "tabs", "suppressAutoHyphens", "kinsoku", "wordWrap", "overflowPunct", "topLinePunct",
  "autoSpaceDE", "autoSpaceDN", "bidi", "adjustRightInd", "snapToGrid", "spacing", "ind", "contextualSpacing",
  "mirrorIndents", "suppressOverlap", "jc", "textDirection", "textAlignment", "textboxTightWrap", "outlineLvl",
  "divId", "cnfStyle", "rPr", "sectPr", "pPrChange",
];

export function patchWordFormatting(xml, changes, editableParagraphs) {
  const layout = [...changes].filter(([key]) => typeof key === "string" && key.startsWith("layout/"));
  if (!layout.length) return xml;
  const model = wordFormatting(xml);
  const { body, root, ns, child, nodes, sections } = model;
  const paragraphIds = new Set(editableParagraphs.map(({ index }) => index));
  const set = (node, name, value) => node.setAttributeNS(ns, (root.prefix || "w") + ":" + name, String(value));
  for (const [key, value] of layout) {
    const [, kind, reference] = key.split("/");
    const index = Number(reference);
    if (!Number.isInteger(index) || index < 0) throw new Error("Invalid Word layout target.");
    if (kind === "section") {
      if (index >= sections.length || !["portrait", "landscape"].includes(value)) {
        throw new Error("Invalid page orientation.");
      }
      const paper = sectionPaper(model, index, value);
      const section = sections[index] ?? ensureChild(model, body, "sectPr", ["p", "tbl", "sectPr"]);
      const pageSize = ensureChild(model, section, "pgSz", SECTION_ORDER);
      set(pageSize, "w", paper.width);
      set(pageSize, "h", paper.height);
      set(pageSize, "orient", value);
      continue;
    }
    if (!paragraphIds.has(index)) throw new Error("The paragraph does not support layout changes.");
    const node = nodes[index];
    const properties = child(node, "pPr") ?? ensureChild(model, node, "pPr", ["pPr", "r", "hyperlink"]);
    if (properties !== node.firstElementChild) node.prepend(properties);
    const amount = Number(value);
    if (kind === "line" && WORD_LINE_SPACING.includes(amount)) {
      const spacing = ensureChild(model, properties, "spacing", PARAGRAPH_ORDER);
      set(spacing, "line", amount);
      set(spacing, "lineRule", "auto");
    } else if (kind === "indent" && Number.isInteger(amount) && amount >= 0 && amount <= MAX_PARAGRAPH_INDENT) {
      const indentation = ensureChild(model, properties, "ind", PARAGRAPH_ORDER);
      const { indentAttribute } = paragraphFormatting(model, index);
      set(indentation, indentAttribute, amount);
      indentation.removeAttributeNS(ns, indentAttribute + "Chars");
    } else if (kind === "align" && WORD_ALIGNMENT.includes(value)) {
      set(ensureChild(model, properties, "jc", PARAGRAPH_ORDER), "val", value);
    } else {
      throw new Error("Invalid Word paragraph layout value.");
    }
  }
  return new XMLSerializer().serializeToString(root);
}
