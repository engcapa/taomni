const identifier = /[\p{L}\p{N}_.\\]/u.source;
const sheet = /(?:(?<sheet>'(?:[^']|'')+'|[\p{L}_][\p{L}\p{N}_.]*)!)?/u.source;
const cell = /(?<col>\$?[A-Z]{1,3})(?<row>\$?[1-9]\d{0,6})/u.source;
const area = /(?::(?<endCol>\$?[A-Z]{1,3})(?<endRow>\$?[1-9]\d{0,6}))?/u.source;
const tokens = new RegExp([
  /"(?:""|[^"])*"/.source,
  /\[[^\]]*\](?:'[^']+'|[\p{L}\p{N}_.]+)!\$?[A-Z]{1,3}\$?\d+(?::\$?[A-Z]{1,3}\$?\d+)?/u.source,
  /\[[^\]]*\]/.source,
  "(?<!" + identifier + ")" + sheet + cell + area + "(?!" + identifier + "|\\s*\\(|!)",
].join("|"), "giu");

const rowIndex = (row) => Number(row.replace("$", "")) - 1;
const columnIndex = (column) => Array.from(column.replace("$", "").toUpperCase())
  .reduce((value, letter) => value * 26 + letter.charCodeAt(0) - 64, 0) - 1;

export function a1Cell(address) {
  const match = /^(\$?[A-Z]{1,3})(\$?[1-9]\d{0,6})$/iu.exec(address);
  if (!match) return null;
  const row = rowIndex(match[2]);
  const column = columnIndex(match[1]);
  return row < 1048576 && column < 16384 ? { row, column } : null;
}

export function a1Rectangle(ref) {
  const [first, last = first, extra] = (ref ?? "").split(":");
  const start = a1Cell(first);
  const end = a1Cell(last);
  return !extra && start && end && start.row <= end.row && start.column <= end.column ? { start, end } : null;
}

export function formulaReferenceAt(formula, start, end) {
  for (const match of formula.matchAll(tokens)) {
    const { col, row, endCol, endRow, sheet: qualifier } = match.groups;
    if (!col || match.index > start || match.index + match[0].length < end) continue;
    if (qualifier?.includes("[") || (!qualifier && formula[match.index - 1] === "!")) continue;
    if (a1Cell(col + row) && (!endCol || a1Cell(endCol + endRow))) return match;
  }
  return null;
}

// A cut column can have dependents below its last stored cell (and vice versa for rows).
export function referencedBandExtent(formula, owner, sheetName, { kind, first, last }) {
  let extent = -1;
  for (const { groups } of formula.matchAll(tokens)) {
    if (!groups.col) continue;
    const qualifier = groups.sheet?.replace(/^'|'$/g, "").replaceAll("''", "'");
    if ((qualifier ?? owner)?.toUpperCase() !== sheetName.toUpperCase()) continue;
    const start = a1Cell(groups.col + groups.row);
    const end = groups.endCol ? a1Cell(groups.endCol + groups.endRow) : start;
    if (!start || !end || Math.max(start[kind], end[kind]) < first || Math.min(start[kind], end[kind]) > last) continue;
    const axis = kind === "row" ? "column" : "row";
    extent = Math.max(extent, start[axis], end[axis]);
  }
  return extent;
}

function mapArea(startRow, endRow, startCol, endCol, permutation) {
  const { start, end, rows } = permutation;
  if (endCol < start.column || startCol > end.column || endRow < start.row || startRow > end.row) {
    return [startRow, endRow];
  }
  const low = Math.max(startRow, start.row);
  const high = Math.min(endRow, end.row);
  const mapped = Array.from({ length: high - low + 1 }, (_, index) => rows.get(low + index) ?? low + index);
  if (mapped.every((row) => row >= low && row <= high)) return [startRow, endRow];
  if (startCol < start.column || endCol > end.column) {
    throw new Error("Sorting this range would split a formula reference. Select all of its columns.");
  }
  if (startRow < low) mapped.push(startRow, low - 1);
  if (endRow > high) mapped.push(high + 1, endRow);
  const first = Math.min(...mapped);
  const last = Math.max(...mapped);
  if (last - first !== endRow - startRow) {
    throw new Error("Sorting this range would split a formula reference into separate rows.");
  }
  return [first, last];
}

function rewriteReference(groups, from, target, permutation, whole) {
  const qualifier = groups.sheet;
  const namespace = qualifier?.startsWith("'") ? qualifier.slice(1, -1).replaceAll("''", "'") : qualifier;
  if ((namespace ?? from)?.toUpperCase() !== target.toUpperCase()) return whole;
  const row = rowIndex(groups.row);
  const col = columnIndex(groups.col);
  if (row >= 1048576 || col >= 16384) return whole;
  const rowLabel = (value, original) => (original.startsWith("$") ? "$" : "") + (value + 1);
  const prefix = qualifier ? qualifier + "!" : "";
  if (!groups.endRow) {
    if (col < permutation.start.column || col > permutation.end.column || !permutation.rows.has(row)) return whole;
    return prefix + groups.col + rowLabel(permutation.rows.get(row), groups.row);
  }
  const endRow = rowIndex(groups.endRow);
  const endCol = columnIndex(groups.endCol);
  if (endRow >= 1048576 || endCol >= 16384) return whole;
  const [first, last] = mapArea(Math.min(row, endRow), Math.max(row, endRow),
    Math.min(col, endCol), Math.max(col, endCol), permutation);
  return prefix + groups.col + rowLabel(row <= endRow ? first : last, groups.row) + ":"
    + groups.endCol + rowLabel(row <= endRow ? last : first, groups.endRow);
}

export function sortedFormula(formula, from, target, permutation) {
  // Excel strings, external workbook references and structured table columns
  // are consumed before ordinary A1 references.
  return formula.replace(tokens, (whole, ...captures) => {
    const groups = captures.at(-1);
    if (!groups.col) return whole;
    const offset = captures.at(-3);
    if (formula[offset - 1] === "!" && !groups.sheet) {
      throw new Error("Sorting cannot safely rewrite this sheet-qualified formula.");
    }
    return rewriteReference(groups, from, target, permutation, whole);
  });
}
