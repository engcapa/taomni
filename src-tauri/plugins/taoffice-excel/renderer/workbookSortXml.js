import { SaxesParser } from "saxes";
import { columnName } from "./workbook.js";
import { a1Cell, a1Rectangle, sortedFormula } from "./workbookSortReferences.js";

const spreadsheet = new Set([
  "http://schemas.openxmlformats.org/spreadsheetml/2006/main",
  "http://purl.oclc.org/ooxml/spreadsheetml/main",
]);
const packageRelations = "http://schemas.openxmlformats.org/package/2006/relationships";
const contentTypes = "http://schemas.openxmlformats.org/package/2006/content-types";
const officeRelations = new Set([
  "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
  "http://purl.oclc.org/ooxml/officeDocument/relationships",
]);
const decoder = new TextDecoder("utf-8", { fatal: true });
const encoder = new TextEncoder();

function readNodes(bytes, keep, namespaces = spreadsheet) {
  const xml = decoder.decode(bytes);
  const stack = [];
  let start, root;
  const parser = new SaxesParser({ xmlns: true });
  parser.on("doctype", () => { throw new Error("Workbook XML cannot declare a document type."); });
  parser.on("opentagstart", () => { start = xml.lastIndexOf("<", parser.position - 1); });
  parser.on("opentag", (tag) => {
    const parent = stack.at(-1);
    const candidate = namespaces.has(tag.uri) && (!stack.length || keep(parent, tag.local));
    const node = candidate ? { tag, start, openEnd: parser.position, children: [], text: "" } : null;
    if (!stack.length) root = node;
    if (parent && node) parent.children.push(node);
    stack.push(node);
  });
  parser.on("text", (value) => { if (stack.at(-1)) stack.at(-1).text += value; });
  parser.on("closetag", () => {
    const node = stack.pop();
    if (!node) return;
    node.end = parser.position;
    node.closeStart = node.tag.isSelfClosing ? node.openEnd - 2 : xml.lastIndexOf("</", node.end - 1);
  });
  parser.write(xml).close();
  if (!root) throw new Error("Could not read a workbook XML part.");
  return { xml, root };
}

const attr = (node, name) => node?.tag.attributes[name]?.value;
const child = (parent, name) => parent.children.find((node) => node.tag.local === name);
const address = (point) => columnName(point.column) + (point.row + 1);
const orderedColumns = new Set([
  "dataConsolidate", "customSheetViews", "mergeCells", "phoneticPr", "conditionalFormatting", "dataValidations",
  "hyperlinks", "printOptions", "pageMargins", "pageSetup", "headerFooter", "rowBreaks", "colBreaks",
  "customProperties", "cellWatches", "ignoredErrors", "smartTags", "drawing", "legacyDrawing", "legacyDrawingHF",
  "drawingHF", "picture", "oleObjects", "controls", "webPublishItems", "tableParts", "extLst",
]);

const worksheetChildren = new Map([
  ["worksheet", new Set(["sheetData", "sheetProtection", "autoFilter", "sortState", ...orderedColumns])],
  ["sheetData", new Set(["row"])],
  ["row", new Set(["c"])],
  ["c", new Set(["f"])],
  ["mergeCells", new Set(["mergeCell"])],
  ["hyperlinks", new Set(["hyperlink"])],
]);

function patch(xml, changes) {
  let cursor = 0;
  const chunks = [];
  for (const { start, end, text } of changes.sort((a, b) => a.start - b.start)) {
    if (cursor > start) throw new Error("Could not apply overlapping workbook sort changes.");
    chunks.push(xml.slice(cursor, start), text);
    cursor = end;
  }
  return chunks.join("") + xml.slice(cursor);
}

function escapeText(value) {
  return value.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
}

function formulaChange(formula, from, target, permutation) {
  const text = sortedFormula(formula.text, from, target, permutation);
  return text === formula.text ? null : { start: formula.openEnd, end: formula.closeStart, text: escapeText(text) };
}

function packageRelationships(parts) {
  return readNodes(parts["xl/_rels/workbook.xml.rels"], (parent, name) =>
    parent?.tag.local === "Relationships" && name === "Relationship", new Set([packageRelations]));
}

export function workbookWorksheets(parts, sheetIds) {
  const { root } = readNodes(parts["xl/workbook.xml"], (parent, name) =>
    (parent?.tag.local === "workbook" && name === "sheets") || (parent?.tag.local === "sheets" && name === "sheet"));
  const rels = packageRelationships(parts).root.children;
  const list = child(root, "sheets")?.children;
  if (!list || list.length !== sheetIds.length) throw new Error("The workbook sheet inventory is incomplete.");
  return list.flatMap((sheet, index) => {
    const id = Object.values(sheet.tag.attributes).find(({ local, uri }) => local === "id" && officeRelations.has(uri))?.value;
    const relation = rels.find((item) => attr(item, "Id") === id);
    const kind = attr(relation, "Type");
    if (!id || !kind) throw new Error("The workbook contains an invalid sheet relationship.");
    if (![...officeRelations].some((uri) => kind === uri + "/worksheet")) return [];
    const target = attr(relation, "Target");
    const path = target && (target.startsWith("/") ? target.slice(1) : "xl/" + target);
    if (!/^xl\/worksheets\/[^/\\]+\.xml$/u.test(path ?? "") || !parts[path]
      || attr(relation, "TargetMode") === "External") throw new Error("A worksheet part could not be located.");
    return [{ sheetId: sheetIds[index], name: attr(sheet, "name"), part: path, index }];
  });
}

export function sortDefinedNames(bytes, sheets, target, permutation) {
  const { root, xml } = readNodes(bytes, (parent, tag) => (parent?.tag.local === "workbook" && tag === "definedNames")
    || (parent?.tag.local === "definedNames" && tag === "definedName"));
  const changes = [];
  for (const name of child(root, "definedNames")?.children ?? []) {
    if (attr(name, "name")?.toLowerCase() === "_xlnm._filterdatabase") continue;
    const sheet = sheets.find(({ index }) => index === Number(attr(name, "localSheetId")));
    const update = formulaChange(name, sheet?.name, target, permutation);
    if (update) changes.push(update);
  }
  return changes.length ? encoder.encode(patch(xml, changes)) : bytes;
}

export function removeCalculationChain(parts) {
  const relFile = "xl/_rels/workbook.xml.rels";
  const manifest = "[Content_Types].xml";
  const relations = packageRelationships(parts);
  const remove = relations.root.children.filter((entry) =>
    [...officeRelations].some((uri) => attr(entry, "Type") === uri + "/calcChain"));
  if (!remove.length) return;
  const files = new Set(remove.map((entry) => {
    const ref = attr(entry, "Target") ?? "";
    const path = ref.startsWith("/") ? ref.slice(1) : "xl/" + ref;
    if (!/^xl\/[^/\\]+\.xml$/u.test(path) || !parts[path]) throw new Error("The workbook calculation chain is invalid.");
    return path;
  }));
  const omit = (nodes) => nodes.map(({ start, end }) => ({ start, end, text: "" }));
  const meta = readNodes(parts[manifest], (parent, name) =>
    parent?.tag.local === "Types" && name === "Override", new Set([contentTypes]));
  parts[relFile] = encoder.encode(patch(relations.xml, omit(remove)));
  parts[manifest] = encoder.encode(patch(meta.xml, omit(meta.root.children.filter((entry) =>
    files.has(attr(entry, "PartName")?.slice(1))))));
  for (const part of files) delete parts[part];
}

function sortState(root, permutation, successor) {
  const { start, end, keyColumn, descending } = permutation;
  const prefix = root.tag.prefix ? root.tag.prefix + ":" : "";
  const range = address(start) + ":" + address(end);
  const key = address({ row: start.row, column: keyColumn }) + ":" + address({ row: end.row, column: keyColumn });
  const text = "<" + prefix + 'sortState ref="' + range + '"><' + prefix + 'sortCondition ref="' + key
    + (descending ? '" descending="1' : "") + '"/></' + prefix + "sortState>";
  const previous = child(root, "sortState");
  const offset = root.children.find(({ tag }) => successor(tag.local))?.start ?? root.closeStart;
  return { start: previous?.start ?? offset, end: previous?.end ?? offset, text };
}

export function rectanglesOverlap(first, other) {
  return first.start.row <= other.end.row && other.start.row <= first.end.row
    && first.start.column <= other.end.column && other.start.column <= first.end.column;
}

function rowChanges(xml, root, from, target, permutation, isSource) {
  const changes = [];
  const owned = new Map();
  const sheetData = child(root, "sheetData");
  if (!sheetData) return changes;
  const { start, end } = permutation;
  let anchor = sheetData.closeStart;
  for (const row of sheetData.children) {
    const number = Number(attr(row, "r")) - 1;
    if (isSource && number > end.row && anchor === sheetData.closeStart) anchor = row.start;
    const inSort = isSource && number >= start.row && number <= end.row;
    if (inSort && attr(row, "s") !== undefined) {
      throw new Error("This range uses whole-row styles. Choose a range with cell-level styles to sort.");
    }
    const columns = [];
    const outside = [];
    const remap = [];
    for (const cell of row.children) {
      const point = a1Cell(attr(cell, "r") ?? "");
      if (!point || point.row !== number) throw new Error("A worksheet row has invalid cell coordinates.");
      const sorting = inSort && point.column >= start.column && point.column <= end.column;
      const formula = child(cell, "f");
      const formulaRange = formula && a1Rectangle(attr(formula, "ref"));
      if (isSource && formulaRange && rectanglesOverlap(formulaRange, permutation)) {
        throw new Error("The selected rows overlap an array or shared formula.");
      }
      const patchFormula = formula && formulaChange(formula, from, target, permutation);
      if (formula && (sorting || patchFormula) && Object.keys(formula.tag.attributes).length) {
        throw new Error("Sorting is unavailable for shared, array, or calculated-table formulas in this range.");
      }
      if (sorting) {
        const newRow = permutation.rows.get(number);
        const newReference = address({ row: newRow, column: point.column });
        const markup = xml.slice(cell.start, cell.openEnd).replace(
          /(\sr\s*=\s*)(["'])([^"']+)\2/u, (_match, name, quote) => name + quote + newReference + quote);
        columns.push([point.column, patch(xml.slice(cell.start, cell.end), [
          { start: 0, end: cell.openEnd - cell.start, text: markup },
          ...(patchFormula ? [{ ...patchFormula, start: patchFormula.start - cell.start, end: patchFormula.end - cell.start }] : []),
        ])]);
      } else {
        outside.push([point.column, cell]);
        if (patchFormula) remap.push(patchFormula);
      }
    }
    if (inSort) owned.set(number, { row, outside, columns, remap });
    else changes.push(...remap);
  }
  const rows = sortedRows(xml, sheetData, owned, permutation);
  if (rows.length) {
    const first = owned.values().next().value?.row.start ?? anchor;
    const last = [...owned.values()].at(-1)?.row.end ?? anchor;
    changes.push({ start: first, end: last, text: rows.join("") });
  }
  return changes;
}

function sortedRows(xml, sheetData, owned, { start, end, rows, visibility }) {
  const sources = new Map([...rows].map(([old, current]) => [current, old]));
  const result = [];
  const tagPrefix = sheetData.tag.prefix ? sheetData.tag.prefix + ":" : "";
  for (let number = start.row; number <= end.row; number++) {
    const current = owned.get(number);
    const columns = owned.get(sources.get(number))?.columns ?? [];
    if (!current && !columns.length) continue;
    const { row, outside, remap } = current ?? {};
    let openTag = row ? xml.slice(row.start, row.openEnd).replace(/\s+spans\s*=\s*(["'])[^"']*\1/u, "")
      .replace(/\/>$/u, ">") : "<" + tagPrefix + 'row r="' + (number + 1) + '">';
    if (visibility?.has(number)) {
      openTag = openTag.replace(/\s+hidden\s*=\s*(["'])[^"']*\1/u, "");
      if (visibility.get(number)) openTag = openTag.slice(0, -1) + ' hidden="1">';
    }
    const values = (outside ?? []).map(([column, cell]) => [column, patch(xml.slice(cell.start, cell.end),
      remap.filter((change) => change.start >= cell.start && change.end <= cell.end)
        .map((change) => ({ ...change, start: change.start - cell.start, end: change.end - cell.start })))]);
    const unparsed = row && patch(xml.slice(row.openEnd, Math.max(row.openEnd, row.closeStart)),
      row.children.map((cell) => ({ start: cell.start - row.openEnd, end: cell.end - row.openEnd, text: "" })));
    if (unparsed?.trim()) throw new Error("Sort a range with standard worksheet rows.");
    result.push(openTag + [...values, ...columns].sort((a, b) => a[0] - b[0]).map(([, value]) => value).join("")
      + "</" + (row?.tag.name ?? tagPrefix + "row") + ">");
  }
  return result;
}

export function sortWorksheetPart(bytes, sheet, target, permutation) {
  const { xml, root } = readNodes(bytes, (parent, tag) => worksheetChildren.get(parent?.tag.local)?.has(tag));
  const source = sheet.name === target;
  if (source) {
    if (child(root, "sheetProtection")) throw new Error("This worksheet is protected.");
    const obstacles = [
      ...(child(root, "mergeCells")?.children ?? []),
      ...(child(root, "hyperlinks")?.children ?? []),
    ];
    if (obstacles.some((node) => {
      const range = a1Rectangle(attr(node, "ref"));
      return !range || rectanglesOverlap(range, permutation);
    })) throw new Error("Sorting this range would split merged cells or hyperlinks.");
  }
  const changes = rowChanges(xml, root, sheet.name, target, permutation, source);
  if (source && !permutation.tablePart) changes.push(sortState(root, permutation, (name) => orderedColumns.has(name)));
  return changes.length ? encoder.encode(patch(xml, changes)) : bytes;
}

export function sortTablePart(bytes, permutation) {
  const { xml, root } = readNodes(bytes, (parent, tag) =>
    parent?.tag.local === "table" && ["sortState", "tableColumns"].includes(tag));
  if (root.tag.local !== "table" || !child(root, "tableColumns")) throw new Error("This Excel table could not be sorted.");
  return encoder.encode(patch(xml, [sortState(root, permutation, (name) => name === "tableColumns")]));
}
