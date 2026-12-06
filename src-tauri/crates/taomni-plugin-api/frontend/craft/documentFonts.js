import { strFromU8, unzipSync } from "fflate";

// The font table and theme alone often list every script Office supports.
// Read references from the actual content first, including the document defaults.
const HANGUL = /\p{Script=Hangul}/u;
const KANA = /[\p{Script=Hiragana}\p{Script=Katakana}]/u;
const HAN = /[\p{Script=Han}\p{Script=Bopomofo}]/u;
const fallbackFamilies = {
  chinese: ["SimSun", "Microsoft YaHei", "Songti SC", "PingFang SC", "Noto Serif CJK SC", "Noto Sans CJK SC", "WenQuanYi Zen Hei"],
  japanese: ["Yu Mincho", "MS Mincho", "Hiragino Mincho ProN", "Hiragino Sans", "Noto Serif CJK JP", "Noto Sans CJK JP"],
  korean: ["Malgun Gothic", "Batang", "Apple SD Gothic Neo", "Noto Serif CJK KR", "Noto Sans CJK KR"],
};

function wordEmphasis(node, name) {
  return [...node.children].some((child) => {
    if (child.localName !== name && child.localName !== name + "Cs") return false;
    const value = [...child.attributes].find((attribute) => attribute.localName === "val")?.value;
    return !["false", "0", "off"].includes(value);
  });
}

export function documentFonts(bytes, extension) {
  const files = [];
  let remaining = 12 << 20;
  const content = extension === "docx"
    ? /^word\/(?:document|styles|header\d+|footer\d+|footnotes|endnotes)\.xml$/
    : /^ppt\/(?:slides\/slide\d+|slideMasters\/slideMaster\d+|slideLayouts\/slideLayout\d+)\.xml$/;
  const theme = /^(?:word|ppt)\/theme\/theme\d+\.xml$/;
  const xml = unzipSync(new Uint8Array(bytes), { filter(part) {
    if ((!content.test(part.name) && !theme.test(part.name)) || part.originalSize > remaining) return false;
    remaining -= part.originalSize;
    files.push(part.name);
    return true;
  } });
  const names = new Set();
  const scripts = new Set();
  let bold = false;
  let italic = false;
  function add(value) {
    const name = value?.trim();
    if (name && !name.startsWith("+") && name.length <= 128 && names.size < 64) names.add(name);
  }
  const parser = new DOMParser();
  for (const file of files.sort((a, b) => Number(theme.test(a)) - Number(theme.test(b)))) {
    const doc = parser.parseFromString(strFromU8(xml[file]), "application/xml");
    for (const node of doc.getElementsByTagName("*")) {
      if (extension === "docx" && node.localName === "rPr") {
        bold ||= wordEmphasis(node, "b");
        italic ||= wordEmphasis(node, "i");
      } else if (extension === "pptx" && ["rPr", "defRPr", "endParaRPr"].includes(node.localName)) {
        bold ||= ["1", "true"].includes(node.getAttribute("b"));
        italic ||= ["1", "true"].includes(node.getAttribute("i"));
      }
      if (node.localName === "rFonts") {
        for (const attr of node.attributes) if (["eastAsia", "ascii", "hAnsi", "cs"].includes(attr.localName)) add(attr.value);
      } else if (["latin", "ea", "cs", "buFont"].includes(node.localName)
        || (node.localName === "font" && ["Hans", "Hant", "Jpan", "Hang"].includes(node.getAttribute("script")))) {
        add(node.getAttribute("typeface"));
      } else if (node.localName === "t") {
        const text = node.textContent;
        if (HANGUL.test(text)) scripts.add("korean");
        if (KANA.test(text)) scripts.add("japanese");
        if (HAN.test(text)) scripts.add("chinese");
      }
    }
  }
  const styles = [];
  if (bold) styles.push("bold");
  if (italic) styles.push("italic");
  // Word paragraph and character styles can supply separate emphasis flags.
  if (bold && italic) styles.push("boldItalic");
  return { families: [...names], fallbacks: [...scripts].map((script) => fallbackFamilies[script]), styles };
}
