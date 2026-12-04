import { appendRelationship, attribute, office, override, readPart, relationshipList, spreadsheet,
  types, workbookEncoder } from "./workbookPackageParts.js";
import { columnName } from "./workbook.js";
import { a1Cell, a1Rectangle } from "./workbookSortReferences.js";

const strictSpreadsheet = "http://purl.oclc.org/ooxml/spreadsheetml/main";
const strictOffice = "http://purl.oclc.org/ooxml/officeDocument/relationships";
const workbooks = [spreadsheet, strictSpreadsheet];
const relationsPath = "xl/_rels/workbook.xml.rels";
const typePath = "[Content_Types].xml";
const styleType = "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml";
const alignmentValues = { top: "top", middle: "center", bottom: "bottom" };

const address = (row, column) => columnName(column) + (row + 1);
const inside = (node, parent) => node.depth === parent.depth + 1
  && node.start >= parent.openingEnd && node.end <= parent.closingStart && node.tag.uri === parent.tag.uri;
const elements = (part, parent, name) => part.tags.filter((node) => inside(node, parent) && node.tag.local === name);
const attr = (node, name) => attribute(node.tag, name);
const xmlElement = (part, node) => part.xml.slice(node.start, node.end);
const qualified = (node, name) => node.tag.prefix ? `${node.tag.prefix}:${name}` : name;

function setAttribute(opening, name, value) {
  // Each match consumes a full attribute, including its quoted value.
  const attributes = /\s+([^\s=]+)\s*=\s*(?:"[^"]*"|'[^']*')/gu;
  for (const match of opening.matchAll(attributes)) {
    if (match[1] === name) return opening.slice(0, match.index) + ` ${name}="${value}"` + opening.slice(match.index + match[0].length);
  }
  return opening.replace(/\/?>$/u, (end) => ` ${name}="${value}"${end}`);
}

function changeOpening(part, node, values) {
  let opening = part.xml.slice(node.start, node.openingEnd);
  for (const [name, value] of Object.entries(values)) opening = setAttribute(opening, name, value);
  return { start: node.start, end: node.openingEnd, text: opening };
}

function replaceRanges(xml, ranges, start = 0, end = xml.length) {
  const chunks = [];
  let offset = start;
  for (const item of ranges.sort((a, b) => a.start - b.start)) {
    if (item.start < offset || item.end > end) throw new Error("The selected worksheet styles overlap.");
    chunks.push(xml.slice(offset, item.start), item.text);
    offset = item.end;
  }
  return chunks.join("") + xml.slice(offset, end);
}

function addChildren(part, node, text, count) {
  const change = changeOpening(part, node, count === undefined ? {} : { count });
  if (node.tag.isSelfClosing) {
    return [{ ...change, text: change.text.slice(0, -2) + ">" + text + `</${node.tag.name}>` }];
  }
  return [...(count === undefined ? [] : [change]), { start: node.closingStart, end: node.closingStart, text }];
}

export function workbookStylePart(parts) {
  const relations = relationshipList(parts[relationsPath]);
  const relation = relations.tags.find((node) => node.depth === 1 && node.tag.local === "Relationship"
    && [office, strictOffice].some((uri) => attr(node, "Type") === uri + "/styles"));
  if (relation) {
    const target = attr(relation, "Target") ?? "";
    const path = target.startsWith("/") ? target.slice(1) : `xl/${target}`;
    if (attr(relation, "TargetMode") === "External" || !/^xl\/(?:[\w.-]+\/)*[\w.-]+\.xml$/u.test(path)
      || path.split("/").some((segment) => segment === ".." || segment === ".") || !parts[path]) {
      throw new Error("The workbook styles part could not be located.");
    }
    return path;
  }
  return undefined;
}

function findStyles(parts, namespace) {
  const existing = workbookStylePart(parts);
  if (existing) return existing;
  const relations = relationshipList(parts[relationsPath]);
  let path = "xl/styles.xml";
  for (let index = 2; parts[path]; index++) path = `xl/styles${index}.xml`;
  const manifest = readPart(parts[typePath], "Types", types);
  parts[typePath] = manifest.append(override(path, styleType));
  parts[relationsPath] = appendRelationship(relations, "styles", path.slice(3), namespace === strictSpreadsheet ? strictOffice : office).bytes;
  parts[path] = workbookEncoder.encode(`<styleSheet xmlns="${namespace}">`
    + '<fonts count="1"><font/></fonts><fills count="2"><fill><patternFill patternType="none"/></fill>'
    + '<fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border/></borders>'
    + '<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>'
    + '<cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs>'
    + '<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>');
  return path;
}

export function ensureWorkbookStyles(parts, sheetPath) {
  const worksheet = readPart(parts[sheetPath], "worksheet", workbooks);
  return findStyles(parts, worksheet.root.tag.uri);
}

function styleIndex(part, parent, name) {
  const nodes = parent ? elements(part, parent, name) : [];
  const added = [];
  const ids = new Map(nodes.map((node, id) => [xmlElement(part, node), id]));
  return {
    nodes,
    add(text) {
      if (!ids.has(text)) {
        ids.set(text, nodes.length + added.length);
        added.push(text);
      }
      return ids.get(text);
    },
    changes: () => added.length ? addChildren(part, parent, added.join(""), nodes.length + added.length) : [],
  };
}

function cloneFont(part, font, value) {
  const underlines = elements(part, font, "u").map(({ start, end }) => ({ start, end, text: "" }));
  if (value) underlines.push(...addChildren(part, font, `<${qualified(font, "u")}/>`));
  return replaceRanges(part.xml, underlines, font.start, font.end);
}

function cloneAlignment(part, xf, axis, value) {
  const [alignment] = elements(part, xf, "alignment");
  const opening = changeOpening(part, xf, { applyAlignment: 1 });
  if (alignment) return replaceRanges(part.xml, [opening, changeOpening(part, alignment, { [axis]: value })], xf.start, xf.end);
  const child = `<${qualified(xf, "alignment")} ${axis}="${value}"/>`;
  if (xf.tag.isSelfClosing) return opening.text.slice(0, -2) + ">" + child + `</${xf.tag.name}>`;
  // XF alignment precedes protection and extensions.
  return opening.text + child + part.xml.slice(xf.openingEnd, xf.end);
}

function planStyles(parts, namespace, field, value) {
  const path = findStyles(parts, namespace);
  const part = readPart(parts[path], "styleSheet", workbooks);
  const child = (local) => elements(part, part.root, local)[0];
  const formats = styleIndex(part, child("cellXfs"), "xf");
  const inherited = styleIndex(part, child("cellStyleXfs"), "xf");
  const fonts = styleIndex(part, child("fonts"), "font");
  const mapped = new Map();
  const indexFor = (style) => {
    const id = style ?? 0;
    if (mapped.has(id)) return mapped.get(id);
    const xf = formats.nodes[id];
    if (!xf) throw new Error("The selected cell has an invalid style.");
    let xml;
    if (field === "underline") {
      const master = inherited.nodes[Number(attr(xf, "xfId"))];
      const fontOwner = master && ["0", "false"].includes(attr(xf, "applyFont")) ? master : xf;
      const font = fonts.nodes[Number(attr(fontOwner, "fontId") ?? (master && attr(master, "fontId")) ?? 0)];
      if (!font) throw new Error("The selected cell has an invalid font.");
      const fontId = fonts.add(cloneFont(part, font, value));
      const opening = changeOpening(part, xf, { fontId, applyFont: 1 });
      xml = opening.text + part.xml.slice(xf.openingEnd, xf.end);
    } else {
      xml = field === "horizontalAlignment" ? cloneAlignment(part, xf, "horizontal", value)
        : cloneAlignment(part, xf, "vertical", alignmentValues[value]);
    }
    const next = formats.add(xml);
    mapped.set(id, next);
    return next;
  };
  return { indexFor, finish() { parts[path] = workbookEncoder.encode(replaceRanges(part.xml, [...fonts.changes(), ...formats.changes()])); } };
}

function updateSheetData(part, sheetData, targets, styleFor) {
  let previousRow = -1;
  const rows = elements(part, sheetData, "row").map((node) => {
    const row = attr(node, "r");
    const index = row === undefined ? previousRow + 1 : Number(row) - 1;
    if (!Number.isInteger(index) || index <= previousRow) throw new Error("The worksheet rows are not in their expected order.");
    previousRow = index;
    return { node, index };
  });
  const createCell = (prefix, row, { column, style }) => `<${prefix} r="${address(row, column)}" s="${styleFor(style)}"/>`;
  const rowTag = qualified(sheetData, "row");
  const makeRow = (row, cells) => `<${rowTag} r="${row + 1}">`
    + cells.map((cell) => createCell(qualified(sheetData, "c"), row, cell)).join("") + `</${rowTag}>`;
  if (sheetData.tag.isSelfClosing) {
    return addChildren(part, sheetData, [...targets].map(([row, cells]) => makeRow(row, cells)).join(""));
  }
  const cellNodes = part.tags.filter((node) => node.depth === sheetData.depth + 2 && node.tag.uri === sheetData.tag.uri
    && node.tag.local === "c" && node.start >= sheetData.openingEnd && node.end <= sheetData.closingStart);
  const changes = [];
  let nextRow = 0;
  let nextCell = 0;
  for (const [row, cells] of targets) {
    while (nextRow < rows.length && rows[nextRow].index < row) nextRow++;
    const { node: rowNode, index } = rows[nextRow] ?? {};
    if (index !== row) {
      const offset = rowNode?.start ?? sheetData.closingStart;
      changes.push({ start: offset, end: offset, text: makeRow(row, cells) });
      continue;
    }
    const newCell = (cell) => createCell(qualified(rowNode, "c"), row, cell);
    if (rowNode.tag.isSelfClosing) {
      changes.push(...addChildren(part, rowNode, cells.map(newCell).join("")));
      continue;
    }
    while (nextCell < cellNodes.length && cellNodes[nextCell].end <= rowNode.openingEnd) nextCell++;
    const physical = [];
    let previousColumn = -1;
    while (nextCell < cellNodes.length && cellNodes[nextCell].end <= rowNode.closingStart) {
      const node = cellNodes[nextCell++];
      const cellAddress = attr(node, "r");
      const point = cellAddress === undefined ? { row, column: previousColumn + 1 } : a1Cell(cellAddress);
      if (!point || point.row !== row || point.column <= previousColumn) throw new Error("The worksheet cells are not in their expected order.");
      previousColumn = point.column;
      physical.push({ node, column: point.column });
    }
    let existing = 0;
    for (const cell of cells) {
      while (existing < physical.length && physical[existing].column < cell.column) existing++;
      const current = physical[existing];
      if (current?.column === cell.column) {
        changes.push(changeOpening(part, current.node, { s: styleFor(cell.style) }));
      } else {
        const offset = current?.node.start ?? rowNode.closingStart;
        changes.push({ start: offset, end: offset, text: newCell(cell) });
      }
    }
  }
  return changes;
}

export function stageWorkbookAppearance(parts, { sheetPath, targets, field, value }) {
  const worksheet = readPart(parts[sheetPath], "worksheet", workbooks);
  const [data] = elements(worksheet, worksheet.root, "sheetData");
  if (!data) throw new Error("The workbook could not locate the selected cells.");
  const [protection] = elements(worksheet, worksheet.root, "sheetProtection");
  if (protection && ["1", "true"].includes(attr(protection, "sheet")) && !["0", "false"].includes(attr(protection, "formatCells"))) {
    throw new Error("The worksheet is protected against cell formatting.");
  }
  const styles = planStyles(parts, worksheet.root.tag.uri, field, value);
  const changes = updateSheetData(worksheet, data, targets, styles.indexFor);
  const [dimension] = elements(worksheet, worksheet.root, "dimension");
  const box = dimension && a1Rectangle(attr(dimension, "ref"));
  if (box) {
    for (const [row, cells] of targets) {
      box.start.row = Math.min(box.start.row, row);
      box.end.row = Math.max(box.end.row, row);
      box.start.column = Math.min(box.start.column, cells[0].column);
      box.end.column = Math.max(box.end.column, cells.at(-1).column);
    }
    const first = address(box.start.row, box.start.column);
    const last = address(box.end.row, box.end.column);
    const ref = first === last ? first : `${first}:${last}`;
    if (ref !== attr(dimension, "ref")) changes.push(changeOpening(worksheet, dimension, { ref }));
  }
  parts[sheetPath] = workbookEncoder.encode(replaceRanges(worksheet.xml, changes));
  styles.finish();
}
