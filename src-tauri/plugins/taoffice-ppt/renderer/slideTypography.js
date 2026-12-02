const hexColor = /^[\da-f]{6}$/iu;
const schemeNames = new Set([
  "bg1", "tx1", "bg2", "tx2", "dk1", "lt1", "dk2", "lt2",
  "accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "hlink", "folHlink", "phClr",
]);
const eastAsian = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}\p{Script=Bopomofo}]/u;
const complex = /[\p{Script=Arabic}\p{Script=Hebrew}\p{Script=Thai}\p{Script=Devanagari}]/u;
const themeSlots = { lt: "latin", ea: "ea", cs: "cs" };

export const slideFontSlots = ["latin", "ea", "cs"];

export function validSlideFontFamily(value) {
  return typeof value === "string" && value.length <= 128 && value.trim() === value && value !== ""
    && !/[+\u0000-\u001f\u007f\uFFFE\uFFFF\p{Cs}]/u.test(value);
}

export function slideColorValue(element, attributes) {
  const value = element === "sysClr" ? attributes.lastClr : attributes.val;
  if (element === "schemeClr" && schemeNames.has(value)) return "scheme:" + value;
  return (element === "srgbClr" || element === "sysClr") && hexColor.test(value ?? "")
    ? "#" + value.toUpperCase() : undefined;
}

export function validSlideFontColor(value) {
  return typeof value === "string" && (value.startsWith("#") && hexColor.test(value.slice(1))
    || value.startsWith("scheme:") && schemeNames.has(value.slice(7)));
}

function resolvedFamily(typeface, theme) {
  if (validSlideFontFamily(typeface)) return typeface;
  const match = /^\+(mj|mn)-(lt|ea|cs)$/u.exec(typeface ?? "");
  return match ? theme?.[match[1]]?.[themeSlots[match[2]]] : undefined;
}

export function slideRunFontFamily(paragraph, run, typography, text = run.text) {
  if (run.fontFamily !== undefined) return run.fontFamily;
  const inherited = typography?.properties ?? [];
  const sources = [paragraph.spans?.[run.span]?.run?.properties, paragraph.defaultTypography, ...inherited];
  const script = eastAsian.test(text ?? "") ? "ea" : complex.test(text ?? "") ? "cs" : "latin";
  for (const slot of script === "latin" ? ["latin"] : [script, "latin"]) {
    for (const { fonts } of sources.filter(Boolean)) {
      const family = resolvedFamily(fonts?.[slot], typography?.fonts);
      if (family) return family;
    }
  }
  return typography?.fonts?.mn.latin;
}

export function slideRunColor(paragraph, run, typography) {
  if (run.fontColor !== undefined) return { value: run.fontColor, transforms: [] };
  const sources = [paragraph.spans?.[run.span]?.run?.properties, paragraph.defaultTypography, ...(typography?.properties ?? [])];
  return sources.find((property) => property?.fill)?.fill;
}

export function drawingTextFill(element, color, transforms = []) {
  if (element === "noFill") return { value: null, transforms: [] };
  return { value: color, transforms };
}

export function drawingColorTransform(type, value) {
  const amount = Number(value) / 100000;
  if (value == null || !Number.isFinite(amount) || !["tint", "shade", "alpha", "alphaMod", "alphaOff"].includes(type)) return undefined;
  return { type, amount };
}

export function slideColorCss(value, typography, transforms = []) {
  if (value === null) return "transparent";
  if (!validSlideFontColor(value)) return undefined;
  const token = value.startsWith("scheme:") ? value.slice(7) : null;
  const color = token ? typography?.colors.get(typography.colorMap.get(token) ?? token) : value;
  if (!color) return undefined;
  const channels = [1, 3, 5].map((index) => parseInt(color.slice(index, index + 2), 16));
  let alpha = 1;
  for (const { type, amount } of transforms) {
    if (type === "alpha") alpha = amount;
    if (type === "alphaMod") alpha *= amount;
    if (type === "alphaOff") alpha += amount;
    if (type === "tint") channels.forEach((channel, i) => { channels[i] = channel + (255 - channel) * amount; });
    if (type === "shade") channels.forEach((channel, i) => { channels[i] = channel * amount; });
  }
  return transforms.length ? "rgba(" + channels.map(Math.round).join(", ") + ", " + Math.max(0, Math.min(1, alpha)) + ")" : color;
}

const fontFallbacks = new Map([
  ["Aptos", "Calibri, Carlito, sans-serif"],
  ["Calibri", "Carlito, sans-serif"],
  ["Cambria", "Caladea, Georgia, serif"],
  ["Times New Roman", "Liberation Serif, serif"],
  ["Courier New", "Liberation Mono, monospace"],
  ["SimSun", "Noto Serif CJK SC, serif"],
  ["KaiTi", "Noto Serif CJK SC, serif"],
]);

export function slideCssFontFamily(family) {
  return validSlideFontFamily(family) ? JSON.stringify(family) + ", " + (fontFallbacks.get(family) ?? "sans-serif") : undefined;
}
