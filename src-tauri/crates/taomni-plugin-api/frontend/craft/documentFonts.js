import { strFromU8, unzipSync } from "fflate";

// The font table and theme alone often list every script Office supports.
// Read references from the actual content first, including the document defaults.
export function documentFontFamilies(bytes, extension) {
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
  function add(value) {
    const name = value?.trim();
    if (name && !name.startsWith("+") && name.length <= 128 && names.size < 64) names.add(name);
  }
  const parser = new DOMParser();
  for (const file of files.sort((a, b) => Number(theme.test(a)) - Number(theme.test(b)))) {
    const doc = parser.parseFromString(strFromU8(xml[file]), "application/xml");
    for (const node of doc.getElementsByTagName("*")) {
      if (node.localName === "rFonts") {
        for (const attr of node.attributes) if (["eastAsia", "ascii", "hAnsi", "cs"].includes(attr.localName)) add(attr.value);
      } else if (["latin", "ea", "cs", "buFont"].includes(node.localName)
        || (node.localName === "font" && ["Hans", "Hant", "Jpan", "Hang"].includes(node.getAttribute("script")))) {
        add(node.getAttribute("typeface"));
      }
    }
  }
  return [...names];
}
