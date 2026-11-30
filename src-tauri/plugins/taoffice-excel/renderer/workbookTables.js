import { columnName } from "./workbook.js";
import { a1Cell, a1Rectangle } from "./workbookSortReferences.js";
import { rectanglesOverlap } from "./workbookSortXml.js";
import { appendRelationship, attribute, newPart, nextNumber, office, override, readPart, relationPart,
  relationshipList, spreadsheet, types, workbookEncoder, xmlText } from "./workbookPackageParts.js";

const TABLE_CONTENT_TYPE = "application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml";

export function workbookRangeAddress(start, end) {
  const address = ({ row, column }) => columnName(column) + (row + 1);
  return address(start) + ":" + address(end);
}

function existingTableMetadata(parts) {
  const tables = Object.keys(parts).filter((path) => /^xl\/tables\/table\d+\.xml$/iu.test(path));
  return tables.map((path) => ({ path, tag: readPart(parts[path], "table", spreadsheet).root.tag }));
}

function tableName(requested, tableTags, workbook) {
  const names = new Set(workbook.tags.filter(({ tag }) => tag.uri === spreadsheet && tag.local === "definedName")
    .map(({ tag }) => attribute(tag, "name")?.toUpperCase()));
  for (const { tag } of tableTags) {
    names.add(attribute(tag, "name")?.toUpperCase());
    names.add(attribute(tag, "displayName")?.toUpperCase());
  }
  const name = requested.trim();
  if (!name) {
    let index = 1;
    while (names.has(`TABLE${index}`)) index++;
    return `Table${index}`;
  }
  if (!/^[\p{L}_][\p{L}\p{N}_.]{0,254}$/u.test(name) || a1Cell(name) || /^R\d*(?:C\d*)?$|^C$/iu.test(name)) {
    throw new Error("Enter a valid Excel table name such as SalesData.");
  }
  if (names.has(name.toUpperCase())) throw new Error("A table or defined name already uses this name.");
  return name;
}

function tableXml(id, name, range, headers) {
  const columns = headers.map((header, index) => `<tableColumn id="${index + 1}" name="${xmlText(header)}"/>`).join("");
  return workbookEncoder.encode(`<?xml version="1.0" encoding="UTF-8" standalone="yes"?>`
    + `<table xmlns="${spreadsheet}" id="${id}" name="${xmlText(name)}" displayName="${xmlText(name)}" ref="${range}" totalsRowShown="0">`
    + `<autoFilter ref="${range}"/><tableColumns count="${headers.length}">${columns}</tableColumns>`
    + '<tableStyleInfo name="TableStyleMedium2" showFirstColumn="0" showLastColumn="0" showRowStripes="1" showColumnStripes="0"/></table>');
}

export function stageWorkbookTable(parts, { sheetPart, start, end, requested, headers }) {
  if (!/^xl\/worksheets\/sheet\d+\.xml$/u.test(sheetPart ?? "")) throw new Error("This worksheet cannot create a table.");
  if (typeof requested !== "string" || !Array.isArray(headers) || headers.length !== end.column - start.column + 1
      || new Set(headers.map((header) => header.toUpperCase())).size !== headers.length
      || headers.some((header) => !header.trim() || header.length > 255 || /[\x00-\x1f\uFFFE\uFFFF\p{Cs}]/u.test(header))) {
    throw new Error("The first row must contain distinct, nonempty text headers.");
  }
  const worksheet = readPart(parts[sheetPart], "worksheet", spreadsheet);
  const selection = { start, end };
  for (const { tag, depth } of worksheet.tags) {
    if (tag.uri !== spreadsheet || !((depth === 1 && tag.local === "autoFilter") || tag.local === "mergeCell")) continue;
    const range = a1Rectangle(attribute(tag, "ref"));
    if (!range || rectanglesOverlap(selection, range)) throw new Error("Select a range outside merged cells and worksheet filters.");
  }
  const lists = worksheet.tags.filter(({ tag, depth }) => depth === 1 && tag.uri === spreadsheet && tag.local === "tableParts");
  if (lists.length > 1) throw new Error("The worksheet has conflicting Excel table definitions.");
  const tableTags = existingTableMetadata(parts);
  const workbook = readPart(parts["xl/workbook.xml"], "workbook", spreadsheet);
  const name = tableName(requested, tableTags, workbook);
  const id = nextNumber(tableTags.map(({ tag }) => Number(attribute(tag, "id"))));
  const path = newPart(parts, "tables", "table");
  const relPart = relationPart(sheetPart);
  const link = appendRelationship(relationshipList(parts[relPart]), "table", `../tables/${path.split("/").at(-1)}`);
  const element = `<tablePart xmlns="${spreadsheet}" xmlns:r="${office}" r:id="${link.id}"/>`;
  const [list] = lists;
  if (list) {
    const inside = (node) => node.depth === 2 && node.start >= list.openingEnd && node.end <= list.closingStart;
    const count = worksheet.tags.filter((node) => inside(node) && node.tag.uri === spreadsheet && node.tag.local === "tablePart").length;
    parts[sheetPart] = worksheet.append(element, list, count + 1);
  } else {
    const extension = worksheet.tags.find(({ tag, depth }) => depth === 1 && tag.uri === spreadsheet && tag.local === "extLst");
    const content = `<tableParts xmlns="${spreadsheet}" count="1">${element}</tableParts>`;
    parts[sheetPart] = extension ? worksheet.insert(content, extension.start) : worksheet.append(content);
  }
  const mediaTypes = readPart(parts["[Content_Types].xml"], "Types", types);
  parts[relPart] = link.bytes;
  parts[path] = tableXml(id, name, workbookRangeAddress(start, end), headers);
  parts["[Content_Types].xml"] = mediaTypes.append(override(path, TABLE_CONTENT_TYPE));
  return { name, path };
}
