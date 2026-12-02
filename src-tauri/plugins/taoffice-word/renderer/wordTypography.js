const DRAWING_NAMESPACES = [
  "http://schemas.openxmlformats.org/drawingml/2006/main",
  "http://purl.oclc.org/ooxml/drawingml/main",
];
const RELATIONSHIPS = "http://schemas.openxmlformats.org/package/2006/relationships";
const THEME_RELATIONSHIPS = [
  "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme",
  "http://purl.oclc.org/ooxml/officeDocument/relationships/theme",
];
const EAST_ASIAN_TEXT = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}]/u;
const COMPLEX_TEXT = /[\p{Script=Arabic}\p{Script=Hebrew}\p{Script=Devanagari}\p{Script=Thai}]/u;
const SIZE = /^\d{1,4}$/u;
const FAMILY = /^[^\u0000-\u001f\u007f]{1,120}$/u;

export const WORD_FONT_SLOTS = [["ascii", "asciiTheme"], ["hAnsi", "hAnsiTheme"], ["eastAsia", "eastAsiaTheme"], ["cs", "cstheme"]];

function rootElement(bytes) {
  return bytes && new DOMParser().parseFromString(new TextDecoder().decode(bytes), "application/xml").documentElement;
}

export function wordThemeFonts(parts) {
  const relations = rootElement(parts?.["word/_rels/document.xml.rels"]);
  const relation = Array.from(relations?.getElementsByTagNameNS(RELATIONSHIPS, "Relationship") ?? [])
    .find((node) => THEME_RELATIONSHIPS.includes(node.getAttribute("Type")) && node.getAttribute("TargetMode") !== "External");
  const target = relation?.getAttribute("Target");
  if (target && !/^\/?(?:[\w.-]+\/)*[\w.-]+\.xml$/u.test(target)) return {};
  const path = target?.startsWith("/") ? target.slice(1) : target ? "word/" + target : "word/theme/theme1.xml";
  const root = rootElement(parts?.[path]);
  if (root?.localName !== "theme" || !DRAWING_NAMESPACES.includes(root.namespaceURI)) return {};
  const ns = root.namespaceURI;
  const scheme = root.getElementsByTagNameNS(ns, "fontScheme")[0];
  const fonts = {};
  for (const kind of ["major", "minor"]) {
    const set = scheme?.getElementsByTagNameNS(ns, kind + "Font")[0];
    const face = (tag) => set?.getElementsByTagNameNS(ns, tag)[0]?.getAttribute("typeface") || undefined;
    fonts[kind + "Ascii"] = fonts[kind + "HAnsi"] = face("latin");
    fonts[kind + "EastAsia"] = face("ea");
    fonts[kind + "Bidi"] = face("cs");
  }
  return fonts;
}

export function validWordFont(name) {
  return typeof name === "string" && FAMILY.test(name) && !!name.trim();
}

export function validWordFontSize(points) {
  return Number.isFinite(points) && points >= 1 && points <= 1638 && Number.isInteger(points * 2);
}

export function validWordColor(value) {
  return value === "auto" || (typeof value === "string" && /^#[0-9a-f]{6}$/iu.test(value));
}

function halfPoints(raw) {
  const points = Number(raw) / 2;
  return (SIZE.test(raw ?? "") && validWordFontSize(points)) ? points : undefined;
}

export function wordRunTypography({ child, attr }, theme, properties, text) {
  const families = {};
  let size;
  let complexSize;
  let color;
  for (const property of properties) {
    const fonts = child(property, "rFonts");
    for (const [slot, themeKey] of WORD_FONT_SLOTS) {
      const themeValue = attr(fonts, themeKey);
      const directValue = attr(fonts, slot);
      if (themeValue || directValue) families[slot] = theme[themeValue] ?? directValue;
    }
    size = halfPoints(attr(child(property, "sz"), "val")) ?? size;
    complexSize = halfPoints(attr(child(property, "szCs"), "val")) ?? complexSize;
    const rgb = attr(child(property, "color"), "val");
    if (rgb) color = /^[a-f\d]{6}$/iu.test(rgb) ? "#" + rgb.toUpperCase() : undefined;
  }
  const complex = COMPLEX_TEXT.test(text);
  const scriptFamily = EAST_ASIAN_TEXT.test(text) ? families.eastAsia : complex ? families.cs : undefined;
  const family = scriptFamily ?? families.ascii ?? families.hAnsi;
  return { fontFamily: validWordFont(family) ? family : undefined, fontSizePt: complex ? complexSize ?? size : size, color };
}

const FONT_FALLBACKS = {
  "Aptos": "Calibri, Carlito",
  "Calibri": "Carlito",
  "Cambria": "Caladea, Georgia, serif",
  "Times New Roman": "Liberation Serif, serif",
  "Courier New": "Liberation Mono, monospace",
  "SimSun": "Noto Serif CJK SC, serif",
  "KaiTi": "Noto Serif CJK SC, serif",
};

export function wordCssFontFamily(family) {
  if (!family) return undefined;
  const fallback = Object.hasOwn(FONT_FALLBACKS, family) ? FONT_FALLBACKS[family] : "sans-serif";
  return JSON.stringify(family) + ", " + fallback;
}

export function wordCharacterStyle({ bold, italic, underline, strike, fontFamily, fontSizePt, color }) {
  const decoration = [underline && "underline", strike && "line-through"].filter(Boolean);
  return {
    fontFamily: wordCssFontFamily(fontFamily) ?? "",
    fontSize: fontSizePt == null ? "" : fontSizePt + "pt",
    color: color ?? "",
    fontWeight: bold ? "bold" : "normal",
    fontStyle: italic ? "italic" : "normal",
    textDecoration: decoration.length ? decoration.join(" ") : "none",
  };
}
