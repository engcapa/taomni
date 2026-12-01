import { SaxesParser } from "saxes";

const namespaces = new Set([
  "http://schemas.openxmlformats.org/spreadsheetml/2006/main",
  "http://purl.oclc.org/ooxml/spreadsheetml/main",
]);
const packageRelationships = new Set(["http://schemas.openxmlformats.org/package/2006/relationships"]);
const tableRelationships = new Set([
  "http://schemas.openxmlformats.org/officeDocument/2006/relationships/table",
  "http://purl.oclc.org/ooxml/officeDocument/relationships/table",
]);
const relationshipNamespaces = new Set([...tableRelationships].map((uri) => uri.slice(0, -6)));
const decoder = new TextDecoder("utf-8", { fatal: true });
const encoder = new TextEncoder();

function inspect(bytes, rootName, childName, allowedNamespaces = namespaces) {
  const xml = decoder.decode(bytes);
  const parser = new SaxesParser({ xmlns: true });
  const stack = [];
  const children = [];
  let root;
  let namespace;
  let prefix;
  let start;
  parser.on("doctype", () => { throw new Error("Workbook XML cannot declare a document type."); });
  parser.on("opentagstart", () => { start = xml.lastIndexOf("<", parser.position - 1); });
  parser.on("opentag", (tag) => {
    if (!stack.length) {
      if (tag.local !== rootName || !allowedNamespaces.has(tag.uri)) throw new Error("Invalid workbook XML part.");
      root = { tag };
      namespace = tag.uri;
      prefix = tag.prefix ? tag.prefix + ":" : "";
    }
    const parent = stack.at(-1);
    let node = null;
    if (parent || (stack.length === 1 && tag.local === childName && tag.uri === namespace)) {
      node = { tag, start, children: [] };
      (parent?.children ?? children).push(node);
    }
    stack.push(node);
  });
  parser.on("closetag", () => {
    const node = stack.pop();
    if (node) node.end = parser.position;
  });
  parser.write(xml).close();
  return { xml, namespace, prefix, children, root };
}

const attr = (node, name) => node.tag.attributes[name]?.value;
const is = (node, name, namespace) => node?.tag.uri === namespace && node.tag.local === name;
const attrOnly = (node, names) => Object.values(node.tag.attributes).every(({ uri, local }) =>
  uri === "http://www.w3.org/2000/xmlns/" || (!uri && names.includes(local)));

export function readWorkbookFilter(bytes, type = "worksheet") {
  const { children, namespace, root } = inspect(bytes, type, "autoFilter");
  if (!children.length) return null;
  const filter = children[0];
  const criteria = new Map();
  const range = attr(filter, "ref");
  const scope = type === "table" ? { name: attr(root, "name"), tableRange: attr(root, "ref") } : {};
  const unsupported = { ...scope, range, criteria, editable: false };
  if (children.length !== 1 || !range || !attrOnly(filter, ["ref"])) return unsupported;
  for (const column of filter.children) {
    const relative = attr(column, "colId");
    const index = Number(relative);
    const [list] = column.children;
    if (!is(column, "filterColumn", namespace) || !attrOnly(column, ["colId"])
      || !/^\d{1,5}$/u.test(relative ?? "") || criteria.has(index)
      || column.children.length !== 1 || !is(list, "filters", namespace) || !attrOnly(list, ["blank"])) return unsupported;
    const blank = attr(list, "blank");
    if (blank !== undefined && !["0", "1", "false", "true"].includes(blank)) return unsupported;
    const values = blank === "1" || blank === "true" ? [null] : [];
    for (const item of list.children) {
      const value = attr(item, "val");
      if (!is(item, "filter", namespace) || item.children.length || !attrOnly(item, ["val"]) || value === undefined) return unsupported;
      values.push(value);
    }
    if (!values.length) return unsupported;
    criteria.set(index, values);
  }
  return { ...scope, range, criteria, editable: true };
}

export function linkedTableParts(base, sheetPart) {
  const sheet = /^xl\/worksheets\/(sheet\d+\.xml)$/u.exec(sheetPart ?? "");
  const relationships = sheet && base["xl/worksheets/_rels/" + sheet[1] + ".rels"];
  if (!relationships) return [];
  const { children: lists, namespace } = inspect(base[sheetPart], "worksheet", "tableParts");
  if (lists.length !== 1) return [];
  const ids = new Set(lists[0].children.filter((node) => is(node, "tablePart", namespace)).map((node) =>
    Object.values(node.tag.attributes).find(({ uri, local }) => relationshipNamespaces.has(uri) && local === "id")?.value)
    .filter(Boolean));
  const { children } = inspect(relationships, "Relationships", "Relationship", packageRelationships);
  const parts = new Set();
  for (const relationship of children) {
    if (!ids.has(attr(relationship, "Id")) || !tableRelationships.has(attr(relationship, "Type"))
      || ![undefined, "Internal"].includes(attr(relationship, "TargetMode"))) continue;
    const target = /^(?:\.\.\/|\/xl\/)tables\/(table\d+\.xml)$/u.exec(attr(relationship, "Target") ?? "");
    if (target && base["xl/tables/" + target[1]]) parts.add("xl/tables/" + target[1]);
  }
  return [...parts];
}

const escapedAttribute = (text) => text.replace(/[&"<\t\r\n]/gu, (character) => ({
  "&": "&amp;", '"': "&quot;", "<": "&lt;", "\t": "&#9;", "\r": "&#13;", "\n": "&#10;",
})[character]);

export function writeWorkbookFilter(bytes, filter) {
  const { xml, prefix, children } = inspect(bytes, filter.type, "autoFilter");
  if (children.length !== 1 || attr(children[0], "ref") !== filter.range) {
    throw new Error("The saved worksheet does not contain the expected AutoFilter range.");
  }
  const [original] = children;
  const conditions = [...filter.criteria].sort(([first], [second]) => first - second).map(([column, values]) => {
    const blanks = values.includes(null) ? ' blank="1"' : "";
    const entries = values.filter((value) => value !== null)
      .map((value) => '<' + prefix + 'filter val="' + escapedAttribute(value) + '"/>').join("");
    return '<' + prefix + 'filterColumn colId="' + column + '"><' + prefix + 'filters' + blanks + '>'
      + entries + '</' + prefix + 'filters></' + prefix + 'filterColumn>';
  }).join("");
  const open = '<' + prefix + 'autoFilter ref="' + filter.range + '"';
  const replacement = conditions ? open + ">" + conditions + "</" + prefix + "autoFilter>" : open + "/>";
  return encoder.encode(xml.slice(0, original.start) + replacement + xml.slice(original.end));
}

// The engine updates the reserved, local name when a worksheet filter is
// enabled or disabled. The package guard compares everything else verbatim.
export function workbookWithoutChangedFilterNames(bytes, scopes) {
  const { xml, children, namespace } = inspect(bytes, "workbook", "definedNames");
  if (children.length > 1) throw new Error("The workbook has repeated defined-name records.");
  const [names] = children;
  if (!names) return bytes;
  const remove = names.children.filter((node) => is(node, "definedName", namespace)
    && attr(node, "name")?.toLowerCase() === "_xlnm._filterdatabase"
    && /^\d+$/u.test(attr(node, "localSheetId") ?? "")
    && scopes.has(Number(attr(node, "localSheetId"))));
  if (!remove.length) return bytes;
  if (remove.length === names.children.length) {
    return encoder.encode(xml.slice(0, names.start) + xml.slice(names.end));
  }
  let cursor = 0;
  const pieces = [];
  for (const node of remove) {
    pieces.push(xml.slice(cursor, node.start));
    cursor = node.end;
  }
  return encoder.encode(pieces.join("") + xml.slice(cursor));
}
