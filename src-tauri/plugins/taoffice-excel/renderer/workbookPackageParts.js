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

export function samePackageMetadata(path, original, candidate) {
  if (!original || !candidate) return false;
  const isManifest = path === "[Content_Types].xml";
  if (!isManifest && path !== "_rels/.rels" && path !== "xl/_rels/workbook.xml.rels") return false;
  const local = isManifest ? "Types" : "Relationships";
  const uri = isManifest ? types : relationships;
  const tagFields = ({ tag, depth }) => [depth, tag.uri, tag.local, Object.values(tag.attributes)
    .filter((entry) => entry.uri !== "http://www.w3.org/2000/xmlns/")
    .map((entry) => [entry.uri, entry.local, entry.value]).sort()];
  const inventory = (bytes) => {
    const { root, tags } = readPart(bytes, local, uri);
    return JSON.stringify([root, ...tags].map(tagFields));
  };
  return inventory(original) === inventory(candidate);
}

export function workbookCalculationRefresh(bytes, requireEnabled = false) {
  const workbook = readPart(bytes, "workbook", [spreadsheet, "http://purl.oclc.org/ooxml/spreadsheetml/main"]);
  const calculation = workbook.tags.find(({ depth, tag }) => depth === 1 && tag.local === "calcPr" && tag.uri === workbook.root.tag.uri);
  const value = calculation && attribute(calculation.tag, "fullCalcOnLoad");
  if (requireEnabled && !["1", "true"].includes(value)) return null;
  if (!value) return bytes;
  const { start, openingEnd } = calculation;
  const opening = workbook.xml.slice(start, openingEnd);
  return workbook.replace(start, openingEnd, opening.replace(/\s+fullCalcOnLoad\s*=\s*(?:"[^"]*"|'[^']*')/u, ""));
}
