import { DRAWING_NS } from "./presentationNotesTemplate.js";
import { drawingColorTransform, slideColorValue } from "./slideTypography.js";

const markerKinds = new Map([
  ["buNone", "none"], ["buChar", "bullet"], ["buBlip", "bullet"], ["buAutoNum", "number"],
]);
const leftMargins = new Map([["bullet", 342900], ["number", 457200]]);
const maxIndent = 51_206_400;
const romanSymbols = [
  [1000, "M"], [900, "CM"], [500, "D"], [400, "CD"], [100, "C"], [90, "XC"],
  [50, "L"], [40, "XL"], [10, "X"], [9, "IX"], [5, "V"], [4, "IV"], [1, "I"],
];

export const slideParagraphListKey = (id) => id + "#paragraph-list";
export const isSlideListMarker = (name) => markerKinds.has(name);
const drawingChildren = (node) => Array.from(node?.children ?? []).filter(({ namespaceURI }) => DRAWING_NS.includes(namespaceURI));

function dimension(value, minimum = 0) {
  const number = Number(value);
  return value != null && value !== "" && Number.isInteger(number) && number >= minimum && number <= maxIndent ? number : undefined;
}

export function resolveSlideParagraphList(properties, level) {
  const attributes = (name) => properties.find((property) => property.hasAttribute(name))?.getAttribute(name);
  const children = properties.flatMap(drawingChildren);
  const marker = children.find(({ localName }) => isSlideListMarker(localName));
  const kind = markerKinds.get(marker?.localName) ?? "none";
  const font = children.find(({ localName }) => localName === "buFont" || localName === "buFontTx");
  const colorSource = children.find(({ localName }) => localName === "buClr" || localName === "buClrTx");
  const color = colorSource?.localName === "buClr" ? drawingChildren(colorSource)[0] : undefined;
  const size = children.find(({ localName }) => ["buSzTx", "buSzPct", "buSzPts"].includes(localName));
  const start = Number(marker?.getAttribute("startAt"));
  return {
    kind, level,
    left: dimension(attributes("marL")) ?? 0,
    right: dimension(attributes("marR")) ?? 0,
    indent: dimension(attributes("indent"), -maxIndent) ?? 0,
    char: marker?.getAttribute("char") || "•",
    scheme: marker?.getAttribute("type") || "arabicPeriod",
    start: Number.isInteger(start) && start >= 1 && start <= 32767 ? start : null,
    font: font?.getAttribute("typeface") || undefined,
    color: color && {
      value: slideColorValue(color.localName, { val: color.getAttribute("val"), lastClr: color.getAttribute("lastClr") }),
      transforms: drawingChildren(color).map((node) => drawingColorTransform(node.localName, node.getAttribute("val"))).filter(Boolean),
    },
    size: { type: size?.localName, value: dimension(size?.getAttribute("val")) },
  };
}

export function slideParagraphListEdit(original, kind) {
  const left = original?.left ?? 0;
  const indent = original?.indent ?? 0;
  const margin = leftMargins.get(kind);
  const hang = indent < 0 && left > 0;
  return {
    kind,
    left: margin == null ? Math.max(0, left + Math.min(0, indent))
      : hang ? left : Math.min(maxIndent, left + Math.max(0, indent) + margin),
    indent: margin == null ? Math.max(0, indent) : hang ? indent : -margin,
  };
}

export function validSlideParagraphListEdit(value) {
  return value && (value.kind === "none" || leftMargins.has(value.kind))
    && Number.isInteger(value.left) && dimension(value.left) !== undefined
    && Number.isInteger(value.indent) && dimension(value.indent, -maxIndent) !== undefined;
}

function formatListNumber(value, scheme) {
  let numeral = String(value);
  if (scheme.startsWith("alpha")) {
    numeral = "";
    for (let index = value; index > 0; index = Math.floor((index - 1) / 26)) {
      numeral = String.fromCharCode(65 + (index - 1) % 26) + numeral;
    }
  } else if (scheme.startsWith("roman") && value <= 3999) {
    numeral = "";
    let index = value;
    for (const [amount, letter] of romanSymbols) {
      numeral += letter.repeat(Math.floor(index / amount));
      index %= amount;
    }
  }
  if (scheme.startsWith("alphaLc") || scheme.startsWith("romanLc")) numeral = numeral.toLowerCase();
  if (scheme.endsWith("ParenBoth")) return "(" + numeral + ")";
  if (scheme.endsWith("ParenR")) return numeral + ")";
  return scheme.endsWith("Plain") ? numeral : numeral + ".";
}

// Number each text body separately, retaining its counters across deeper levels.
export function slideListMarkers(paragraphStyles, edits) {
  const counters = new Map();
  return Array.from(paragraphStyles ?? [], ([id, { list }]) => {
    const edit = edits.get(slideParagraphListKey(id));
    const resolved = edit ? { ...list, ...edit, char: "•", scheme: "arabicPeriod", start: null } : list;
    if (!resolved) return undefined;

    const { kind, level, scheme, start, char, font } = resolved;
    for (const depth of counters.keys()) if (depth > level) counters.delete(depth);
    if (kind !== "number") {
      counters.delete(level);
      if (kind !== "bullet") return resolved;
      return { ...resolved, text: font === "Symbol" && char === "\uf0b7" ? "•" : char };
    }

    const previous = counters.get(level);
    const number = start ?? (previous?.scheme === scheme ? previous.number + 1 : 1);
    counters.set(level, { scheme, number });
    return { ...resolved, text: formatListNumber(number, scheme) };
  });
}
