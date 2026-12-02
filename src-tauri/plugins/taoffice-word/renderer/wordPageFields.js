import { wordBodyPictures } from "./wordPictures.js";
import { wordPageFieldValue } from "./wordPageNumbers.js";
import { wordCharacterStyle, wordRunTypography } from "./wordTypography.js";

const PART_PATH = /^word\/(?:header|footer)[\w.-]*\.xml$/u;
const xmlNamespace = "http://www.w3.org/XML/1998/namespace";
const encoder = new TextEncoder();
const formats = new Map([
  ["Arabic", "decimal"], ["ROMAN", "upperRoman"], ["roman", "lowerRoman"],
]);

function pageField(instruction) {
  const [keyword, ...switches] = instruction.trim().split(/\s+/u);
  const name = keyword.toUpperCase();
  if (name !== "PAGE" && name !== "NUMPAGES") return null;
  let format;
  for (let index = 0; index < switches.length; index += 2) {
    const value = switches[index + 1];
    if (switches[index] !== "\\*" || !value) return null;
    if (/^(?:mergeformat|charformat)$/iu.test(value)) continue;
    if (!formats.has(value)) return null;
    format = formats.get(value);
  }
  return { name, format };
}

function parseWordFields(parts, ns, createReplacement, includePlain = false) {
  const decoder = new TextDecoder();
  const parser = new DOMParser();
  for (const [path, bytes] of Object.entries(parts)) {
    if (!PART_PATH.test(path)) continue;
    const xml = decoder.decode(bytes);
    if (!includePlain && !/\b(?:fldChar|fldSimple)\b/u.test(xml)) continue;
    const root = parser.parseFromString(xml, "application/xml").documentElement;
    if (root.namespaceURI !== ns || !["hdr", "ftr"].includes(root.localName)) continue;
    for (const paragraph of [...root.getElementsByTagNameNS(ns, "p")]) {
      transformParagraph(paragraph, ns, createReplacement(path, xml, paragraph));
    }
  }
}

function paragraphNodes(paragraph, ns) {
  const nodes = [];
  const pending = [...paragraph.children].reverse();
  while (pending.length) {
    const node = pending.pop();
    if (node.namespaceURI !== ns || node.localName === "p" || node.localName === "del") continue;
    if (["fldSimple", "fldChar", "instrText", "t"].includes(node.localName)) nodes.push(node);
    else {
      for (let child = node.lastElementChild; child; child = child.previousElementSibling) pending.push(child);
    }
  }
  return nodes;
}

function transformParagraph(paragraph, ns, replacement) {
  const attr = (node, name) => node.getAttributeNS(ns, name);
  const locked = (node) => ["1", "true", "on"].includes(attr(node, "fldLock"));
  const fields = [];
  const simple = [];
  for (const node of paragraphNodes(paragraph, ns)) {
    const type = node.localName;
    if (type === "fldSimple") {
      if (fields.length) fields.at(-1).nested = true;
      const field = !fields.length && !locked(node) && pageField(attr(node, "instr") ?? "");
      simple.push({ node, field });
      continue;
    }
    if (type === "fldChar" && attr(node, "fldCharType") === "begin") {
      if (fields.length) fields.at(-1).nested = true;
      fields.push({ instruction: "", cached: [], separator: null, locked: locked(node) });
      continue;
    }
    const candidate = fields.at(-1);
    if (!candidate) continue;
    if (type === "fldChar") {
      const kind = attr(node, "fldCharType");
      if (kind === "separate") candidate.separator = node;
      if (kind !== "end") continue;
      fields.pop();
      if (fields.length || candidate.locked || candidate.nested) continue;
      const field = pageField(candidate.instruction);
      if (field && candidate.separator) replaceComplex(candidate, field, ns, replacement);
    } else if (type === "instrText" && !candidate.separator) {
      candidate.instruction += node.textContent;
    } else if (type === "t" && candidate.separator) {
      candidate.cached.push(node);
    }
  }
  for (const { node, field } of simple) {
    const cached = node.getElementsByTagNameNS(ns, "r")[0];
    if (field) node.replaceWith(createResultRun(node, cached, ns, replacement(field)));
    else node.replaceWith(...node.childNodes);
  }
}

function createResultRun(node, styleRun, ns, result) {
  const create = (name) => node.ownerDocument.createElementNS(ns, (node.prefix || "w") + ":" + name);
  const run = create("r");
  const style = [...(styleRun?.children ?? [])].find((child) => child.namespaceURI === ns && child.localName === "rPr");
  if (style) run.append(style.cloneNode(true));
  const text = create("t");
  text.setAttributeNS(xmlNamespace, "xml:space", "preserve");
  text.textContent = result;
  run.append(text);
  return run;
}

function replaceComplex({ cached, separator }, field, ns, replacement) {
  const result = replacement(field);
  const first = cached[0];
  const run = first?.parentElement;
  const hidden = [...(run?.children ?? [])].some((child) => child.namespaceURI === ns
    && ["fldChar", "instrText"].includes(child.localName));
  if (first && !hidden) {
    first.textContent = result;
    for (const text of cached.slice(1)) text.remove();
  } else {
    separator.parentElement.after(createResultRun(separator, run ?? separator.parentElement, ns, result));
    for (const text of cached) text.remove();
  }
}

function fieldMarker(xml, index) {
  let marker = "TAOMNI_PAGE_FIELD_" + index + "_";
  while (xml.includes(marker)) marker += "_";
  return marker;
}

export function markWordPageFields(parts, ns, fields) {
  const changed = new Map();
  const nonce = crypto.getRandomValues(new Uint32Array(4)).join("_");
  parseWordFields(parts, ns, (path, xml, paragraph) => (field) => {
    const marker = fieldMarker(xml, nonce + "_" + fields.size);
    fields.set(marker, field);
    changed.set(path, paragraph.ownerDocument);
    return marker;
  });
  if (!changed.size) return parts;
  const serializer = new XMLSerializer();
  const rewritten = { ...parts };
  for (const [path, xml] of changed) rewritten[path] = encoder.encode(serializer.serializeToString(xml));
  return rewritten;
}

export function renderWordFieldValues(node, fields, sheet, total) {
  const walker = node.ownerDocument.createTreeWalker(node, NodeFilter.SHOW_TEXT);
  for (let text = walker.nextNode(); text; text = walker.nextNode()) {
    const field = fields.get(text.data);
    if (field) text.data = wordPageFieldValue(field, sheet, total);
  }
}

export function readWordPageFields(parts, model) {
  const { ns, child, attr } = model;
  const fields = new Map();
  const source = [];
  const pictures = new Map();
  parseWordFields(parts, ns, (path, xml, paragraph) => {
    if (["hdr", "ftr"].includes(paragraph.parentElement.localName)) {
      source.push({ path, paragraph });
      if (!pictures.has(path)) {
        const nodes = [...paragraph.ownerDocument.getElementsByTagNameNS(ns, "p")];
        pictures.set(path, new Map([...wordBodyPictures({ ns, nodes }, parts, path)]
          .map(([index, images]) => [nodes[index], images])));
      }
    }
    return (field) => {
      const marker = fieldMarker(xml, fields.size);
      fields.set(marker, field);
      return marker;
    };
  }, true);
  const decorations = new Map();
  for (const { path, paragraph } of source) {
    const properties = child(paragraph, "pPr");
    const value = attr(child(properties, "jc"), "val");
    const alignment = ["left", "center", "right"].includes(value) ? value : undefined;
    const runs = paragraphNodes(paragraph, ns).filter((text) => text.localName === "t").map((text) => {
      const run = child(text.parentElement, "rPr");
      const style = wordCharacterStyle({ ...wordRunTypography(model, {}, [run], text.textContent),
        bold: !!child(run, "b"), italic: !!child(run, "i") });
      const field = fields.get(text.textContent);
      return field ? { style, field } : { style, text: text.textContent };
    });
    for (const image of [...(pictures.get(path)?.get(paragraph) ?? [])].reverse()) {
      runs.splice(image.spans, 0, { image });
    }
    if (!runs.length) continue;
    if (!decorations.has(path)) decorations.set(path, []);
    decorations.get(path).push({ runs, alignment });
  }
  return decorations;
}
