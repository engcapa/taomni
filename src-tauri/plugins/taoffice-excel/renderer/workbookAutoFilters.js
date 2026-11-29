import { columnName } from "./workbook.js";
import { linkedTableParts, readWorkbookFilter, writeWorkbookFilter } from "./workbookFilterXml.js";

const MAX_FILTER_CELLS = 4096;
const valueKey = (value) => value === null ? null : value.toLowerCase();
const filterValue = (cell) => cell.displayText === "" ? null : cell.displayText;
const address = ({ row, column }) => columnName(column) + (row + 1);

function point(text) {
  const [, letters, row] = /^\$?([A-Z]{1,3})\$?([1-9]\d{0,6})$/u.exec(text) ?? [];
  if (!letters) return null;
  const column = Array.from(letters).reduce((index, letter) => index * 26 + letter.charCodeAt(0) - 64, 0) - 1;
  return { row: Number(row) - 1, column };
}

function bounds(range, limit = MAX_FILTER_CELLS) {
  if (!range) return null;
  const [first, last, extra] = range.split(":");
  const start = point(first);
  const end = point(last ?? first);
  if (extra || !start || !end || end.row >= 1048576 || end.column >= 16384 || start.row >= end.row
    || start.column > end.column || (end.row - start.row + 1) * (end.column - start.column + 1) > limit) return null;
  return { start, end };
}

function conditionKeys(conditions) {
  return [...conditions].map(([column, values]) => [column, new Set(values.map(valueKey))]);
}

function excluded(line, conditions) {
  return conditions.some(([column, values]) => !values.has(valueKey(filterValue(line[column]))));
}

export class WorkbookAutoFilters {
  constructor(handle, base, sheets) {
    this.handle = handle;
    this.base = base;
    this.parts = new Map(sheets.map(({ source, anchor }) => [anchor.sheet.sheetId, source?.part]));
    this.tables = new Map(sheets.map(({ source, anchor, tables }) => [
      anchor.sheet.sheetId, this.readTableFilters(source?.part, tables),
    ]));
    this.originals = new Map();
  }

  readTableFilters(sheetPart, tables) {
    if (!tables.length) return [];
    const linked = new Map();
    try {
      for (const part of linkedTableParts(this.base, sheetPart)) {
        const filter = readWorkbookFilter(this.base[part], "table");
        if (filter) linked.set(filter.name, { ...filter, part });
      }
    } catch {
      // The rest of the worksheet can still open with its original table parts.
      linked.clear();
    }
    return tables.flatMap((table) => {
      const full = bounds(table.anchor.a1, Infinity);
      if (!full) return [];
      const filter = linked.get(table.name);
      const range = filter?.tableRange === table.anchor.a1 && table.headerRows === 1 ? filter.range : null;
      const dataEnd = { ...full.end, row: full.end.row - table.totalsRows };
      const expected = address(full.start) + ":" + address(dataEnd);
      const region = bounds(range);
      const criteria = filter?.criteria ?? new Map();
      return [{
        part: filter?.part, key: filter?.part ?? table.id, type: "table", name: table.name, range, full, criteria,
        editable: !!filter?.editable && range === expected && !!region
          && [...criteria.keys()].every((column) => column <= region.end.column - region.start.column),
      }];
    });
  }

  original(sheetId, index) {
    if (this.originals.has(sheetId)) return this.originals.get(sheetId);
    const part = this.parts.get(sheetId);
    const range = this.handle.sheetInfoFor(index).autoFilter;
    let filter;
    if (part && this.base[part] && /^xl\/worksheets\/sheet\d+\.xml$/u.test(part)) {
      try {
        filter = range ? readWorkbookFilter(this.base[part]) : null;
      } catch {
        // Other workbook features can still read and preserve this part.
      }
    }
    const region = filter?.range && bounds(filter.range);
    const editable = filter !== undefined && ((!filter && !range) || (filter?.editable && region && filter.range === range
      && [...filter.criteria.keys()].every((column) => column <= region.end.column - region.start.column)));
    const original = { part, key: sheetId, type: "worksheet", range: range ?? null,
      editable: !!editable, criteria: filter?.criteria ?? new Map() };
    this.originals.set(sheetId, original);
    return original;
  }

  current(edits, sheetId, index) {
    return edits.get(sheetId) ?? this.original(sheetId, index);
  }

  tableFilters(edits, sheetId) {
    return this.tables.get(sheetId).map((table) => edits.get(table.key) ?? table);
  }

  overlaps(other, region) {
    const rows = other.full ?? bounds(other.range, Infinity);
    return rows && rows.start.row <= region.end.row && region.start.row <= rows.end.row;
  }

  editable(filter, peers, region) {
    return filter.editable && (!region || !peers.some((peer) => this.overlaps(peer, region)));
  }

  project(edits, sheetId, index) {
    const filter = this.current(edits, sheetId, index);
    return this.projectFilter(filter, this.tableFilters(edits, sheetId));
  }

  projectTables(edits, sheetId, index) {
    const tables = this.tableFilters(edits, sheetId);
    const sheet = this.current(edits, sheetId, index);
    return tables.filter((table) => table.range)
      .map((table) => this.projectFilter(table, [sheet, ...tables.filter((peer) => peer !== table)]));
  }

  projectFilter(filter, peers) {
    const region = bounds(filter.range, Infinity) ?? filter.full ?? null;
    return {
      key: filter.type === "table" ? filter.key : undefined,
      name: filter.name,
      editable: this.editable(filter, peers, region), range: filter.range, region,
      columns: [...filter.criteria.keys()],
    };
  }

  readRows(index, region) {
    const sheetId = this.handle.sheetInfo().sheetIds[index];
    const { start, end } = region;
    const range = { kind: "rowCol", start: { row: start.row + 1, col: start.column }, end: { row: end.row, col: end.column } };
    const result = this.handle.readCells({ ranges: [{ sheetId, range }] });
    if (!result.ok) throw new Error("Could not read the AutoFilter rows.");
    return result.ranges[0].cells;
  }

  selectionRange(index, first, last) {
    if (first.row === last.row && first.column === last.column) {
      const { usedRange } = this.handle.selectionData(index, first.row, first.column, "usedRange");
      if (usedRange) {
        return address({ row: usedRange.top, column: usedRange.left }) + ":"
          + address({ row: usedRange.bottom, column: usedRange.right });
      }
    }
    return address(first) + ":" + address(last);
  }

  toggle(edits, sheetId, index, start, end) {
    const current = this.current(edits, sheetId, index);
    if (!current.editable) throw new Error("The worksheet AutoFilter is read only.");
    const range = current.range ? null : this.selectionRange(index, start, end);
    const region = bounds(current.range ?? range);
    if (!region) throw new Error("Select a filter range with a heading and up to 4,096 cells.");
    if (!this.editable(current, this.tableFilters(edits, sheetId), region)) {
      throw new Error("This range overlaps a table. Use its header filters for these rows.");
    }
    const visibility = current.range ? this.rowOperations(index, current, new Map()) : { ops: [], hidden: new Set() };
    return {
      filter: { ...current, range, criteria: new Map(), hidden: visibility.hidden },
      ops: [{ type: "setAutoFilter", sheet: index, range }, ...visibility.ops],
    };
  }

  values(edits, sheetId, index, column, tableKey) {
    const sheet = this.current(edits, sheetId, index);
    const tables = this.tableFilters(edits, sheetId);
    const filter = tableKey === undefined ? sheet : tables.find((table) => table.key === tableKey);
    const region = bounds(filter?.range);
    const peers = tableKey === undefined ? tables : [sheet, ...tables.filter((table) => table !== filter)];
    if (!region || !this.editable(filter, peers, region) || !Number.isSafeInteger(column)
      || column < region.start.column || column > region.end.column) throw new Error("The column filter is unavailable.");
    const relative = column - region.start.column;
    const rows = this.readRows(index, region);
    const current = filter.criteria.get(relative) ?? null;
    const observed = new Map(rows.map((line) => {
      const value = filterValue(line[relative]);
      return [valueKey(value), value];
    }));
    for (const value of current ?? []) observed.set(valueKey(value), value);
    return { filter, relative, current, values: [...observed.values()] };
  }

  set(edits, sheetId, index, column, selected, tableKey) {
    const { filter, relative, current, values } = this.values(edits, sheetId, index, column, tableKey);
    let next = null;
    if (selected !== null) {
      if (!Array.isArray(selected) || !selected.length || !selected.every((value) => values.includes(value))
        || selected.some((value) => value !== null && /[\x00-\x08\x0b\x0c\x0e-\x1f\ufffe\uffff\p{Cs}]/u.test(value))) {
        throw new Error("Select one or more values from this column.");
      }
      const requested = new Set(selected);
      if (requested.size < values.length) next = values.filter((value) => requested.has(value));
    }
    const criteria = new Map(filter.criteria);
    if (next) criteria.set(relative, next);
    else criteria.delete(relative);
    const { ops, hidden } = this.rowOperations(index, filter, criteria);
    if (!ops.length && JSON.stringify(next) === JSON.stringify(current)) return null;
    return { filter: { ...filter, criteria, hidden }, ops };
  }

  rowOperations(index, previous, criteria) {
    const region = bounds(previous.range);
    const rows = this.readRows(index, region);
    const originalKeys = conditionKeys(previous.criteria);
    const nextKeys = conditionKeys(criteria);
    const hidden = new Set();
    const ops = [];
    for (const [offset, line] of rows.entries()) {
      const row = region.start.row + offset + 1;
      const invisible = this.handle.cellRect(index, row, region.start.column).h === 0;
      const owned = previous.hidden ? previous.hidden.has(row) : invisible && excluded(line, originalKeys);
      const exclude = excluded(line, nextKeys);
      if (exclude && (!invisible || owned)) hidden.add(row);
      if (exclude === invisible || (!exclude && !owned)) continue;
      ops.push({ type: "setRowVisibility", sheet: index, row, hidden: exclude });
    }
    return { ops, hidden };
  }

  stage(candidate, edits) {
    for (const filter of edits.values()) {
      if (filter.range) candidate[filter.part] = writeWorkbookFilter(candidate[filter.part], filter);
    }
  }
}
