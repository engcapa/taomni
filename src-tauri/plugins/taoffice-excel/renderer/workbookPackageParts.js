import { SaxesParser } from "saxes";

export const office = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
export const relationships = "http://schemas.openxmlformats.org/package/2006/relationships";
export const spreadsheet = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
export const types = "http://schemas.openxmlformats.org/package/2006/content-types";
export const workbookEncoder = new TextEncoder();
const decoder = new TextDecoder("utf-8", { fatal: true });

export function xmlText(value) {
  return String(value).replace(/[\u0000-\u0008\u000B\u000C\u000E-\u001F\uFFFE\uFFFF]/gu, "").replace(/[<>&"']/gu, (char) => ({
    "<": "&lt;", ">": "&gt;", "&": "&amp;", '"': "&quot;", "'": "&apos;",
  })[char]);
}

export function readPart(bytes, local, uri, initial) {
  const xml = bytes ? decoder.decode(bytes) : initial;
  if (!xml) throw new Error("A required workbook part is missing.");
  const parser = new SaxesParser({ xmlns: true });
  const tags = [];
  const stack = [];
  let start, root;
  parser.on("doctype", () => { throw new Error("A workbook part cannot declare a document type."); });
  parser.on("opentagstart", () => { start = xml.lastIndexOf("<", parser.position - 1); });
  parser.on("opentag", (tag) => {
    const depth = stack.length;
    const node = { tag, depth, start, openingEnd: parser.position };
    if (depth === 0) {
      const namespaces = Array.isArray(uri) ? uri : [uri];
      if (tag.local !== local || !namespaces.includes(tag.uri)) throw new Error("This workbook part format is unsupported.");
      root = node;
    } else {
      tags.push(node);
    }
    stack.push(node);
  });
  parser.on("closetag", () => {
    const node = stack.pop();
    node.end = parser.position;
    node.closingStart = node.tag.isSelfClosing ? node.openingEnd - 2 : xml.lastIndexOf("</", node.end - 1);
  });
  parser.write(xml).close();
  if (!root) throw new Error("A required workbook part is empty.");
  function replace(start, end, content) {
    return workbookEncoder.encode(xml.slice(0, start) + content + xml.slice(end));
  }
  function append(content, node = root, count) {
    let opening = xml.slice(node.start, node.openingEnd);
    if (count !== undefined) {
      const countAttribute = /\s+count\s*=\s*(?:"[^"]*"|'[^']*')/u;
      opening = countAttribute.test(opening) ? opening.replace(countAttribute, ` count="${count}"`)
        : opening.replace(/\/?>$/u, (end) => ` count="${count}"${end}`);
    }
    if (node.tag.isSelfClosing) {
      return replace(node.start, node.end, opening.slice(0, -2) + ">" + content + `</${node.tag.name}>`);
    }
    return replace(node.start, node.closingStart, opening + xml.slice(node.openingEnd, node.closingStart) + content);
  }
  return { tags, root, xml, append, replace, insert(content, offset) { return replace(offset, offset, content); } };
}

export const attribute = (tag, name, uri = "") => Object.values(tag.attributes)
  .find((entry) => entry.local === name && entry.uri === uri)?.value;

export function nextNumber(values) {
  const used = new Set(values);
  let id = 1;
  while (used.has(id)) id++;
  return id;
}

export function relationPart(part) {
  const index = part.lastIndexOf("/");
  return part.slice(0, index + 1) + "_rels/" + part.slice(index + 1) + ".rels";
}

export function newPart(parts, folder, prefix) {
  const pattern = new RegExp("^xl/" + folder + "/" + prefix + "(\\d+)\\.xml$", "iu");
  const used = Object.keys(parts).flatMap((name) => {
    const match = pattern.exec(name);
    return match ? [Number(match[1])] : [];
  });
  return "xl/" + folder + "/" + prefix + nextNumber(used) + ".xml";
}

export function relationshipList(bytes) {
  return readPart(bytes, "Relationships", relationships, '<Relationships xmlns="' + relationships + '"/>');
}

export function appendRelationship(part, kind, target, namespace = office) {
  const existing = part.tags.filter(({ depth }) => depth === 1).map(({ tag }) => attribute(tag, "Id"));
  const id = "rId" + nextNumber(existing.filter((value) => /^rId\d+$/u.test(value)).map((value) => Number(value.slice(3))));
  return { id, bytes: part.append('<Relationship xmlns="' + relationships + '" Id="' + id + '" Type="'
    + namespace + "/" + kind + '" Target="' + xmlText(target) + '"/>') };
}

export function override(part, mime) {
  return '<Override xmlns="' + types + '" PartName="/' + xmlText(part) + '" ContentType="' + mime + '"/>';
}

// Recalculation can invalidate the optional calculation chain. Verify the
// package part, workbook relationship and content type as one change.
export function workbookWithoutStaleChain(base, candidate) {
  const path = "xl/calcChain.xml";
  if (!base[path] || candidate[path] || !workbookCalculationRefresh(candidate["xl/workbook.xml"], true)) return base;
  const relPath = "xl/_rels/workbook.xml.rels";
  const rels = relationshipList(base[relPath]);
  const manifest = readPart(base["[Content_Types].xml"], "Types", types);
  const rel = rels.tags.filter(({ depth, tag }) => depth === 1 && tag.uri === relationships
    && tag.local === "Relationship" && attribute(tag, "Type") === office + "/calcChain"
    && ["calcChain.xml", "/" + path].includes(attribute(tag, "Target")) && attribute(tag, "TargetMode") !== "External");
  const mime = manifest.tags.filter(({ depth, tag }) => depth === 1 && tag.uri === types && tag.local === "Override"
    && attribute(tag, "PartName") === "/" + path
    && attribute(tag, "ContentType") === "application/vnd.openxmlformats-officedocument.spreadsheetml.calcChain+xml");
  if (rel.length !== 1 || mime.length !== 1) return base;
  const next = { ...base, [relPath]: rels.replace(rel[0].start, rel[0].end, ""),
    "[Content_Types].xml": manifest.replace(mime[0].start, mime[0].end, "") };
  delete next[path];
  return next;
}

export function samePackageMetadata(path, original, candidate) {
  if (!original || !candidate) return false;
  const isManifest = path === "[Content_Types].xml";
  if (!isManifest && path !== "_rels/.rels" && path !== "xl/_rels/workbook.xml.rels") return false;
  const local = isManifest ? "Types" : "Relationships";
  const uri = isManifest ? types : relationships;
  const tagFields = ({ tag, depth }) => [depth, tag.uri, tag.local, Object.values(tag.attributes)
    .filter((entry) => entry.uri !== "http://www.w3.org/2000/xmlns/")
    .map((entry) => [entry.uri, entry.local, entry.value]).sort()];
  const before = readPart(original, local, uri);
  const after = readPart(candidate, local, uri);
  const extensions = new Set(before.tags.filter(({ tag }) => tag.local === "Default")
    .map(({ tag }) => attribute(tag, "Extension")));
  // Some older writers declare every part with an Override. Drop the
  // writer-added defaults when restoring that original manifest.
  const defaults = { xml: "application/xml", rels: "application/vnd.openxmlformats-package.relationships+xml" };
  const entries = after.tags.filter(({ tag, depth }) => {
    const extension = attribute(tag, "Extension");
    return !(isManifest && depth === 1 && tag.uri === types && tag.local === "Default"
      && !extensions.has(extension) && Object.hasOwn(defaults, extension) && attribute(tag, "ContentType") === defaults[extension]);
  });
  return JSON.stringify([before.root, ...before.tags].map(tagFields)) === JSON.stringify([after.root, ...entries].map(tagFields));
}

export function workbookCalculationRefresh(bytes, requireEnabled = false) {
  const workbook = readPart(bytes, "workbook", [spreadsheet, "http://purl.oclc.org/ooxml/spreadsheetml/main"]);
  const props = workbook.tags.find(({ depth, tag }) => depth === 1 && tag.local === "workbookPr" && tag.uri === workbook.root.tag.uri);
  const calculation = workbook.tags.find(({ depth, tag }) => depth === 1 && tag.local === "calcPr" && tag.uri === workbook.root.tag.uri);
  const value = calculation && attribute(calculation.tag, "fullCalcOnLoad");
  if (requireEnabled && !["1", "true"].includes(value)) return null;
  // The writer omits an explicit false for the default 1900 date system.
  const edits = [];
  if (props && ["0", "false"].includes(attribute(props.tag, "date1904"))) {
    edits.push([props, /\s+date1904\s*=\s*(?:"(?:0|false)"|'(?:0|false)')/u]);
  }
  if (value) edits.push([calculation, /\s+fullCalcOnLoad\s*=\s*(?:"[^"]*"|'[^']*')/u]);
  if (!edits.length) return bytes;
  let xml = workbook.xml;
  for (const [node, pattern] of edits.sort(([a], [b]) => b.start - a.start)) {
    xml = xml.slice(0, node.start) + xml.slice(node.start, node.openingEnd).replace(pattern, "") + xml.slice(node.openingEnd);
  }
  return workbookEncoder.encode(xml);
}
