import { columnName } from "./workbook.js";
import { a1Cell, formulaReferenceAt } from "./workbookSortReferences.js";

export function referenceSpan(first, last) {
  return {
    start: { row: Math.min(first.row, last.row), column: Math.min(first.column, last.column) },
    end: { row: Math.max(first.row, last.row), column: Math.max(first.column, last.column) },
  };
}

function address({ row, column }) {
  return columnName(column) + (row + 1);
}

export function pointReference(first, last, sheetName) {
  const { start, end } = referenceSpan(first, last);
  const startAddress = address(start);
  const endAddress = address(end);
  const plainName = sheetName && /^[\p{L}_][\p{L}\p{N}_.]*$/u.test(sheetName)
    && !a1Cell(sheetName) && !/^R\d+C\d+$/iu.test(sheetName);
  const qualifier = plainName ? sheetName : sheetName && "'" + sheetName.replaceAll("'", "''") + "'";
  const prefix = qualifier ? qualifier + "!" : "";
  return prefix + startAddress + (endAddress === startAddress ? "" : ":" + endAddress);
}

function outsideQuotedParts(prefix) {
  let quote = "";
  let brackets = 0;
  for (const char of prefix) {
    if (quote) {
      if (quote === char) quote = "";
    } else if (!brackets && (char === '"' || char === "'")) {
      quote = char;
    } else if (char === "[") {
      brackets++;
    } else if (char === "]") {
      brackets--;
    }
  }
  return !quote && !brackets;
}

export function formulaPointSlot(value, start, end, pointed) {
  if (!value.startsWith("=")) return null;
  if (pointed && start === end && end === pointed.end) return { start: pointed.start, end };
  const before = value.slice(0, start).trimEnd();
  if (!outsideQuotedParts(before)) return null;
  if (start !== end) {
    const token = formulaReferenceAt(value, start, end);
    return token?.index === start && token[0].length === end - start ? { start, end } : null;
  }
  const after = value.slice(end).trimStart();
  return /[=(,+*/^&<>;{-]$/u.test(before)
    && (!after || /^[),;:}+\-*/^&<>=]/u.test(after)) ? { start, end } : null;
}

export function replaceFormulaReference(value, { start, end }, replacement) {
  return { value: value.slice(0, start) + replacement + value.slice(end), start, end: start + replacement.length };
}

function anchorCell(column, row) {
  const fixedColumn = column.startsWith("$");
  const fixedRow = row.startsWith("$");
  if (fixedColumn) return column.slice(1) + row;
  if (fixedRow) return "$" + column + row.slice(1);
  return "$" + column + "$" + row;
}

export function cycleFormulaReference(value, start, end) {
  if (!value.startsWith("=")) return null;
  const token = formulaReferenceAt(value, start, end);
  if (!token || !outsideQuotedParts(value.slice(0, token.index))) return null;
  const { col, row, endCol, endRow, sheet } = token.groups;
  const prefix = sheet ? sheet + "!" : "";
  const replacement = prefix + anchorCell(col, row) + (endCol ? ":" + anchorCell(endCol, endRow) : "");
  return replaceFormulaReference(value, { start: token.index, end: token.index + token[0].length }, replacement);
}
