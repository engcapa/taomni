import { strFromU8, unzipSync } from "fflate";

// The font table and theme alone often list every script Office supports.
// Read references from the actual content first, including the document defaults.
const HANGUL = /\p{Script=Hangul}/u;
const KANA = /[\p{Script=Hiragana}\p{Script=Katakana}]/u;
const HAN = /[\p{Script=Han}\p{Script=Bopomofo}]/u;
const themeScripts = { Hans: "chinese", Hant: "chinese", Jpan: "japanese", Hang: "korean" };
const fallbackFamilies = {
  chinese: ["SimSun", "Microsoft YaHei", "Songti SC", "PingFang SC", "Noto Serif CJK SC", "Noto Sans CJK SC", "WenQuanYi Zen Hei"],
  japanese: ["Yu Mincho", "MS Mincho", "Hiragino Mincho ProN", "Hiragino Sans", "Noto Serif CJK JP", "Noto Sans CJK JP"],
  korean: ["Malgun Gothic", "Batang", "Apple SD Gothic Neo", "Noto Serif CJK KR", "Noto Sans CJK KR"],
};
const PDF_BASE14 = new Set([
  "courier", "helvetica", "times", "times-roman", "timesroman", "symbol", "zapfdingbats",
]);
const PDF_FAMILY_ALIASES = new Map([
  ["microsoftyahei", "Microsoft YaHei"],
  ["microsoftyaheiui", "Microsoft YaHei UI"],
  ["microsoftjhenghei", "Microsoft JhengHei"],
  ["malgungothic", "Malgun Gothic"],
  ["msgothic", "MS Gothic"],
  ["msmincho", "MS Mincho"],
  ["mspgothic", "MS PGothic"],
  ["mspmincho", "MS PMincho"],
  ["yugothic", "Yu Gothic"],
  ["yumincho", "Yu Mincho"],
  ["pingfangsc", "PingFang SC"],
  ["pingfangtc", "PingFang TC"],
  ["songtisc", "Songti SC"],
  ["heitisc", "Heiti SC"],
  ["notosanscjksc", "Noto Sans CJK SC"],
  ["notoserifcjksc", "Noto Serif CJK SC"],
  ["notosanscjkjp", "Noto Sans CJK JP"],
  ["notoserifcjkjp", "Noto Serif CJK JP"],
  ["notosanscjkkr", "Noto Sans CJK KR"],
  ["notoserifcjkkr", "Noto Serif CJK KR"],
  ["timesnewroman", "Times New Roman"],
  ["timesnewromanps", "Times New Roman"],
  ["timesnewromanpsmt", "Times New Roman"],
  ["arialmt", "Arial"],
  ["couriernew", "Courier New"],
  ["couriernewps", "Courier New"],
  ["couriernewpsmt", "Courier New"],
]);

export function scriptFallbackFamilies(script) {
  const list = fallbackFamilies[script];
  return list ? [...list] : [];
}

function detectScripts(text, scripts) {
  if (!text) return;
  if (HANGUL.test(text)) scripts.add("korean");
  if (KANA.test(text)) scripts.add("japanese");
  if (HAN.test(text)) scripts.add("chinese");
}

function decodePdfName(raw) {
  if (!raw.includes("#")) return raw;
  const out = [];
  for (let i = 0; i < raw.length; i++) {
    if (raw[i] === "#" && i + 2 < raw.length && /^[0-9a-fA-F]{2}$/.test(raw.slice(i + 1, i + 3))) {
      out.push(Number.parseInt(raw.slice(i + 1, i + 3), 16));
      i += 2;
    } else {
      out.push(raw.charCodeAt(i) & 0xff);
    }
  }
  try {
    return new TextDecoder("utf-8", { fatal: false }).decode(new Uint8Array(out));
  } catch {
    return raw;
  }
}

export function normalizePdfFontName(raw) {
  const decoded = decodePdfName(String(raw ?? "").trim()).replace(/^[A-Z]{6}\+/, "").trim();
  if (!decoded) return null;
  let bold = false;
  let italic = false;
  let base = decoded;
  const styleMatch = /[-,](BoldItalic|BoldOblique|Bold|Italic|Oblique|Regular|Roman|Medium|Light|Normal|MT|PSMT|PS)$/i.exec(base);
  if (styleMatch) {
    const tag = styleMatch[1].toLowerCase();
    if (tag.includes("bold")) bold = true;
    if (tag.includes("italic") || tag.includes("oblique")) italic = true;
    base = base.slice(0, styleMatch.index);
    const second = /[-,](Bold|Italic|Oblique|PS|MT)$/i.exec(base);
    if (second) {
      const tag2 = second[1].toLowerCase();
      if (tag2.includes("bold")) bold = true;
      if (tag2.includes("italic") || tag2.includes("oblique")) italic = true;
      base = base.slice(0, second.index);
    }
  }
  const compact = base.replace(/[\s_-]+/g, "").toLowerCase();
  if (PDF_BASE14.has(base.toLowerCase()) || PDF_BASE14.has(compact)) {
    return { family: null, bold, italic, script: null };
  }
  const family = PDF_FAMILY_ALIASES.get(compact) ?? base.replace(/[_]+/g, " ").trim();
  let script = null;
  if (/^(?:stsong|stheiti|stfangsong|stkaiti|simsun|nsimsun|simhei|fangsong|kaiti|msung|mhei|mingliu|pmingliu|microsoftyahei|microsoftjhenghei|pingfang|songti|heiti|notosanscjksc|notoserifcjksc|notosanscjktc|notoserifcjktc|wqy)/i.test(compact)) {
    script = "chinese";
  } else if (/^(?:heisei|kozmin|kozgopro|msgothic|msmincho|mspgothic|mspmincho|yugothic|yumincho|hiragino|notosanscjkjp|notoserifcjkjp)/i.test(compact)) {
    script = "japanese";
  } else if (/^(?:hygothic|hysmyeongjo|malgun|batang|gulim|dotum|applesdgothic|notosanscjkkr|notoserifcjkkr)/i.test(compact)) {
    script = "korean";
  }
  return { family: family && family.length <= 128 ? family : null, bold, italic, script };
}

function pdfDocumentFonts(bytes) {
  const view = new Uint8Array(bytes);
  const capped = view.subarray(0, Math.min(view.byteLength, 8 << 20));
  let latin = "";
  for (let i = 0; i < capped.length; i += 0x8000) {
    latin += String.fromCharCode(...capped.subarray(i, Math.min(capped.length, i + 0x8000)));
  }
  const names = new Set();
  const scripts = new Set();
  let bold = false;
  let italic = false;
  function add(value) {
    const name = value?.trim();
    if (name && name.length <= 128 && names.size < 64) names.add(name);
  }
  for (const match of latin.matchAll(/\/BaseFont\s*\/([^\s\/\[\]()<>]+)/g)) {
    const parsed = normalizePdfFontName(match[1]);
    if (!parsed) continue;
    if (parsed.family) add(parsed.family);
    if (parsed.bold) bold = true;
    if (parsed.italic) italic = true;
    if (parsed.script) scripts.add(parsed.script);
  }
  for (const match of latin.matchAll(/\/Ordering\s*\(\s*(GB1|CNS1|Japan1|Korea1)\s*\)/g)) {
    const ordering = match[1];
    if (ordering === "GB1" || ordering === "CNS1") scripts.add("chinese");
    else if (ordering === "Japan1") scripts.add("japanese");
    else if (ordering === "Korea1") scripts.add("korean");
  }
  if (/\/(?:UniGB|GBK|GB-|UniCNS|B5pc|ETen-B5)/.test(latin)) scripts.add("chinese");
  if (/\/(?:UniJIS|90ms-RKSJ|90pv-RKSJ)/.test(latin)) scripts.add("japanese");
  if (/\/(?:UniKS|KSC-)/.test(latin)) scripts.add("korean");
  // Detect uncompressed UTF-8 CJK text (for example XMP metadata or form strings).
  try {
    detectScripts(new TextDecoder("utf-8", { fatal: false }).decode(capped.subarray(0, Math.min(capped.length, 1 << 20))), scripts);
  } catch { /* ignore */ }
  const styles = [];
  if (bold) styles.push("bold");
  if (italic) styles.push("italic");
  if (bold && italic) styles.push("boldItalic");
  return { families: [...names], fallbacks: [...scripts].map((script) => fallbackFamilies[script]), styles };
}

function wordEmphasis(node, name) {
  return [...node.children].some((child) => {
    if (child.localName !== name && child.localName !== name + "Cs") return false;
    const value = [...child.attributes].find((attribute) => attribute.localName === "val")?.value;
    return !["false", "0", "off"].includes(value);
  });
}

export function documentFonts(bytes, extension) {
  if (extension === "pdf") return pdfDocumentFonts(bytes);
  const files = [];
  let remaining = 12 << 20;
  const content = extension === "docx"
    ? /^word\/(?:document|styles|header\d+|footer\d+|footnotes|endnotes)\.xml$/
    : extension === "xlsx"
      ? /^xl\/(?:styles|sharedStrings|worksheets\/sheet\d+|comments\d+|drawings\/drawing\d+)\.xml$/
      : /^ppt\/(?:slides\/slide\d+|slideMasters\/slideMaster\d+|slideLayouts\/slideLayout\d+)\.xml$/;
  const theme = /^(?:word|ppt|xl)\/theme\/theme\d+\.xml$/;
  const xml = unzipSync(new Uint8Array(bytes), { filter(part) {
    if ((!content.test(part.name) && !theme.test(part.name)) || part.originalSize > remaining) return false;
    remaining -= part.originalSize;
    files.push(part.name);
    return true;
  } });
  const names = new Set();
  const scripts = new Set();
  const themeScriptFonts = new Map();
  let bold = false;
  let italic = false;
  function add(value) {
    const name = value?.trim();
    if (name && !name.startsWith("+") && name.length <= 128 && names.size < 64) names.add(name);
  }
  const parser = new DOMParser();
  for (const file of files.sort((a, b) => Number(theme.test(a)) - Number(theme.test(b)))) {
    const doc = parser.parseFromString(strFromU8(xml[file]), "application/xml");
    const isTheme = theme.test(file);
    for (const node of doc.getElementsByTagName("*")) {
      if (extension === "docx" && node.localName === "rPr") {
        bold ||= wordEmphasis(node, "b");
        italic ||= wordEmphasis(node, "i");
      } else if (extension === "xlsx" && (node.localName === "font" || node.localName === "rPr")) {
        bold ||= wordEmphasis(node, "b") || ["1", "true"].includes(node.getAttribute("b"));
        italic ||= wordEmphasis(node, "i") || ["1", "true"].includes(node.getAttribute("i"));
      } else if (["pptx", "xlsx"].includes(extension) && ["rPr", "defRPr", "endParaRPr"].includes(node.localName)) {
        bold ||= ["1", "true"].includes(node.getAttribute("b"));
        italic ||= ["1", "true"].includes(node.getAttribute("i"));
      }
      if (node.localName === "rFonts") {
        for (const attr of node.attributes) if (["eastAsia", "ascii", "hAnsi", "cs"].includes(attr.localName)) add(attr.value);
      } else if (extension === "xlsx" && (node.localName === "name" || node.localName === "rFont")
        && ["font", "rPr"].includes(node.parentElement?.localName)) {
        add(node.getAttribute("val"));
      } else if (["latin", "ea", "cs", "buFont"].includes(node.localName)) {
        add(node.getAttribute("typeface"));
      } else if (node.localName === "font" && isTheme) {
        const tag = node.getAttribute("script");
        const script = themeScripts[tag];
        const typeface = node.getAttribute("typeface")?.trim();
        // Themes list both Hans and Hant fonts for Chinese; load at most one theme font per
        // detected script (preferring Hans over Hant) so large TTC fallbacks do not crowd out bold faces.
        if (script && scripts.has(script) && typeface && !typeface.startsWith("+")) {
          const existing = themeScriptFonts.get(script);
          if (!existing || (tag === "Hans" && existing.tag !== "Hans")) {
            themeScriptFonts.set(script, { tag, typeface });
          }
        }
      } else if (node.localName === "t" || (extension === "xlsx" && node.localName === "v")) {
        detectScripts(node.textContent, scripts);
      }
    }
  }
  for (const { typeface } of themeScriptFonts.values()) add(typeface);
  const styles = [];
  if (bold) styles.push("bold");
  if (italic) styles.push("italic");
  // Word paragraph and character styles can supply separate emphasis flags.
  if (bold && italic) styles.push("boldItalic");
  return { families: [...names], fallbacks: [...scripts].map((script) => fallbackFamilies[script]), styles };
}
