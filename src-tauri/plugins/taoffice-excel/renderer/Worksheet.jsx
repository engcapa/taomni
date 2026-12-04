import { WorksheetPictures } from "./WorksheetPictures.jsx";
import { mergedOrigin, mergedRangeAt, moveInMergedSheet } from "./worksheetMerges.js";
import { ChevronDown, Filter } from "lucide-react";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton";
import { cellKey, columnName, COLUMNS, ROWS, tsv } from "./workbook.js";
import { excelEditKey } from "./workbookEdits.js";
import { CellEdit } from "./CellEdit.jsx";
import { WorkbookChartLayer } from "./WorkbookChart.jsx";
import { a1Cell } from "./workbookSortReferences.js";
import { workbookBorderStyles } from "./workbookStyles.js";
import { referenceSpan } from "./workbookFormulaPoint.js";
import { useWorkbookFormulaPoint } from "./useWorkbookFormulaPoint.js";
import { WorksheetCellMenu, worksheetMenuAvailable } from "./WorksheetCellMenu.jsx";
import { WorksheetHeaderMenu, worksheetHeaderMenuAvailable } from "./WorksheetHeaderMenu.jsx";

const { React } = globalThis.__taomniHost;
const { useLayoutEffect, useMemo, useRef, useState } = React;

export function Worksheet({ range, cursor, move, active, pending, label, platform, editor, located,
  sheetId = range.sheet, sheetName, loadingSheet, sheetNavigation, projectionFailed,
  referenceViewport, setReferenceViewport, onBrowseSheet, onReturnToSheet }) {
  const { window, start } = range;
  const current = useRef(null);
  const nameBox = useRef(null);
  const grid = useRef(null);
  const restoreFocus = useRef(null);
  const [anchor, setAnchor] = useState(null);
  const [clipboardError, setClipboardError] = useState(false);
  const [draft, setDraft] = useState(null);
  const [nameInput, setNameInput] = useState(null);
  const [cellMenu, setCellMenu] = useState(null);
  const [headerMenu, setHeaderMenu] = useState(null);
  const editing = draft !== null;
  const cells = useMemo(() => new Map(window.cells.map((cell) => {
    const address = columnName(cell.column) + (cell.row + 1);
    const edit = editor.edits.get(excelEditKey(range.sheet, address));
    return [cellKey(cell.row, cell.column), edit ? { ...cell, original: cell.value, value: edit.value } : cell];
  })), [window, range.sheet, editor.edits]);
  const selected = cells.get(cellKey(cursor.row, cursor.column));
  const address = columnName(cursor.column) + (cursor.row + 1);
  const editable = editor.permitted && !editor.saving && !editor.busy && !pending && !!selected?.editType;
  const editInput = loadingSheet ? "" : selected?.formula ? "=" + selected.formula : selected?.input ?? selected?.value ?? "";
  const rowCount = Math.min(ROWS, window.rows - start.row);
  const columnCount = Math.min(COLUMNS, window.columns - start.column);
  const hiddenRows = new Set(window.hiddenRows);
  const hiddenColumns = new Set(window.hiddenColumns);
  const displayRows = Array.from({ length: rowCount }, (_, offset) => start.row + offset)
    .filter((row) => !hiddenRows.has(row));
  const displayColumns = Array.from({ length: columnCount }, (_, offset) => start.column + offset)
    .filter((column) => !hiddenColumns.has(column));
  const activeRow = hiddenRows.has(cursor.row) ? (displayRows.find((row) => row > cursor.row) ?? displayRows.at(-1)) : cursor.row;
  const activeColumn = hiddenColumns.has(cursor.column)
    ? (displayColumns.find((column) => column > cursor.column) ?? displayColumns.at(-1)) : cursor.column;
  const formulaPoint = useWorkbookFormulaPoint({ draft, setDraft, active: active && editor.formulaBar,
    pending, range, cursor, grid, platform, sheetId, sheetName, projectionFailed, setReferenceViewport, onBrowseSheet });
  React.useImperativeHandle(sheetNavigation, () => ({
    beforeSwitch: formulaPoint.beforeSwitch,
    switchSheet() {
      restoreFocus.current = null;
      formulaPoint.switchSheet();
    },
  }));
  const reference = draft?.reference?.sheet === range.sheet && draft.reference;
  const bounds = reference && referenceSpan(reference.first, reference.last);

  useLayoutEffect(() => {
    setAnchor(null);
    setNameInput(null);
    setCellMenu(null);
    setHeaderMenu(null);
  }, [range.sheet]);

  useLayoutEffect(() => {
    if (!active || editing || pending) return;
    const point = mergedOrigin(window.merges, { row: activeRow ?? cursor.row, column: activeColumn ?? cursor.column });
    const nextRow = hiddenRows.has(point.row) ? activeRow ?? cursor.row : point.row;
    const nextCol = hiddenColumns.has(point.column) ? activeColumn ?? cursor.column : point.column;
    if (nextRow !== cursor.row || nextCol !== cursor.column) {
      setAnchor(null);
      editor.onSelect?.({ row: nextRow, column: nextCol });
      move({ row: nextRow, column: nextCol });
    }
  }, [active, activeRow, activeColumn, cursor, editing, editor, move, pending, window.merges]);

  useLayoutEffect(() => {
    const field = current.current;
    const request = restoreFocus.current;
    if (!active || pending || !field || request?.sheet !== range.sheet) return;
    restoreFocus.current = null;
    const owner = field.ownerDocument;
    if (owner.activeElement === request.opener || owner.activeElement === owner.body
      || grid.current?.contains(owner.activeElement)) {
      field.focus();
      field.scrollIntoView?.({ block: "nearest", inline: "nearest" });
    }
  }, [cursor, range, active, editing, pending]);

  useLayoutEffect(() => {
    if (!located || !active || pending || located !== cursor) return;
    setAnchor(null);
    current.current?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [located, cursor, active, pending]);

  function select(point, extend = false, focus = true) {
    const next = mergedOrigin(window.merges, point);
    const inWindow = next.row >= start.row && next.row < start.row + rowCount
      && next.column >= start.column && next.column < start.column + columnCount;
    const from = anchor ?? cursor;
    setAnchor(extend && inWindow ? { row: from.row, column: from.column } : null);
    restoreFocus.current = focus ? { sheet: range.sheet, opener: grid.current?.ownerDocument.activeElement } : null;
    if (focus && !inWindow) grid.current?.focus();
    editor.onSelect?.(extend && inWindow ? { row: from.row, column: from.column } : next, next);
    move(next);
  }

  function startEdit(place = "cell", value = editInput) {
    setDraft({ place, value, point: cursor, address, original: selected.original ?? selected.value,
      initialValue: editInput, type: selected.editType, sheet: range.sheet,
      dimensions: { rows: window.rows, columns: window.columns, usedEnd: window.usedEnd, hiddenRows: window.hiddenRows, merges: window.merges } });
  }

  function selectBand(kind, index, extend = false, focusHeader = null) {
    const firstRow = displayRows[0] ?? start.row;
    const lastRow = displayRows.at(-1) ?? (start.row + rowCount - 1);
    const firstCol = displayColumns[0] ?? start.column;
    const lastCol = displayColumns.at(-1) ?? (start.column + columnCount - 1);
    let nextCursor;
    let nextAnchor;
    if (kind === "row") {
      const fromRow = extend ? Math.min(cursor.row, index) : index;
      const toRow = extend ? Math.max(cursor.row, index) : index;
      nextCursor = { row: fromRow, column: firstCol };
      nextAnchor = { row: toRow, column: lastCol };
    } else {
      const fromCol = extend ? Math.min(cursor.column, index) : index;
      const toCol = extend ? Math.max(cursor.column, index) : index;
      nextCursor = { row: firstRow, column: fromCol };
      nextAnchor = { row: lastRow, column: toCol };
    }
    setAnchor({ ...nextAnchor, bandKind: kind });
    restoreFocus.current = focusHeader ? null : { sheet: range.sheet, opener: grid.current?.ownerDocument.activeElement };
    editor.onSelect?.({ ...nextAnchor, bandKind: kind }, nextCursor);
    move(nextCursor);
    focusHeader?.focus({ preventScroll: true });
    return { start: nextCursor, end: nextAnchor };
  }

  function clearSelection() {
    const kind = anchor?.bandKind;
    if (kind && editor.headerMenu) {
      const first = Math.min(cursor[kind], anchor[kind]);
      const last = Math.max(cursor[kind], anchor[kind]);
      void editor.headerMenu.clear(kind, first, last);
    } else {
      void editor.clear?.(range.sheet, anchor ?? cursor, cursor);
    }
  }

  function onGridKey(event) {
    if (editing || !active || pending || event.nativeEvent.isComposing || event.keyCode === 229
      || event.altKey || event.target.closest("button")) return;
    if ((event.key === "ContextMenu" || event.shiftKey && event.key === "F10") && !event.ctrlKey && !event.metaKey) {
      if (event.target.closest("th[data-row-index], th[data-col-index]")) openHeaderMenu(event, false);
      else openCellMenu(event, false);
      return;
    }
    if (event.key === "Escape" && !event.ctrlKey && !event.metaKey && !event.shiftKey && editor.cutRange) {
      event.preventDefault();
      event.stopPropagation();
      editor.cancelCut?.();
      return;
    }
    const mod = platform === "macos" ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
    if (editable && !event.ctrlKey && !event.metaKey && !event.shiftKey && event.key === "F2") {
      event.preventDefault();
      event.stopPropagation();
      startEdit();
      return;
    }
    if (editable && editor.formulaBar && !event.ctrlKey && !event.metaKey && event.key.length === 1) {
      event.preventDefault();
      event.stopPropagation();
      startEdit("cell", event.key);
      return;
    }
    if (mod && event.key.toLowerCase() === "c") {
      if (editor.copy) return;
      event.preventDefault();
      event.stopPropagation();
      setClipboardError(false);
      void navigator.clipboard.writeText(tsv(cells, anchor ?? cursor, cursor)).catch(() => setClipboardError(true));
      return;
    }
    if (editor.clear && (event.key === "Delete" || event.key === "Backspace") && !event.ctrlKey && !event.metaKey) {
      event.preventDefault();
      event.stopPropagation();
      clearSelection();
      return;
    }
    if ((event.key === "Tab" || event.key === "Enter") && (event.ctrlKey || event.metaKey)) return;
    if (event.key === "Tab" && !editor.formulaBar) return;
    if (event.key === "F6" && !event.ctrlKey && !event.metaKey && nameBox.current) {
      event.preventDefault();
      nameBox.current.focus();
      return;
    }
    const next = moveInMergedSheet(event, cursor, window);
    if (!next) return;
    event.preventDefault();
    event.stopPropagation();
    select(next, event.shiftKey && event.key !== "Enter" && event.key !== "Tab");
  }

  const inRange = (row, column) => row >= Math.min(cursor.row, anchor?.row ?? cursor.row)
    && row <= Math.max(cursor.row, anchor?.row ?? cursor.row)
    && column >= Math.min(cursor.column, anchor?.column ?? cursor.column)
    && column <= Math.max(cursor.column, anchor?.column ?? cursor.column);
  const cut = editor.cutRange?.sheetId === range.sheet ? editor.cutRange : null;
  const inCutRange = (row, column) => Boolean(cut && row >= cut.start.row && row <= cut.end.row
    && column >= cut.start.column && column <= cut.end.column);
  const cellMenuAvailable = active && worksheetMenuAvailable && !editing && !pending && Boolean(editor.contextMenu);
  const headerMenuAvailable = active && worksheetHeaderMenuAvailable() && !editing && !pending && Boolean(editor.headerMenu);
  const menuOpen = cellMenuAvailable && cellMenu && cellMenu.sheet === range.sheet
    && inRange(cellMenu.target.row, cellMenu.target.column);
  const headerMenuOpen = headerMenuAvailable && headerMenu && headerMenu.sheet === range.sheet;
  useLayoutEffect(() => {
    if (cellMenu && !menuOpen) setCellMenu(null);
    if (headerMenu && !headerMenuOpen) setHeaderMenu(null);
  }, [cellMenu, menuOpen, headerMenu, headerMenuOpen]);

  function openHeaderMenu(event, pointer) {
    if (!headerMenuAvailable) return;
    const headerEl = event.target.closest("th[data-row-index], th[data-col-index]");
    if (!headerEl || !grid.current?.contains(headerEl)) return;
    const isRow = headerEl.hasAttribute("data-row-index");
    const index = Number(isRow ? headerEl.dataset.rowIndex : headerEl.dataset.colIndex);
    if (!Number.isInteger(index)) return;
    event.preventDefault();
    event.stopPropagation();
    setCellMenu(null);
    const minRow = Math.min(cursor.row, anchor?.row ?? cursor.row);
    const maxRow = Math.max(cursor.row, anchor?.row ?? cursor.row);
    const minCol = Math.min(cursor.column, anchor?.column ?? cursor.column);
    const maxCol = Math.max(cursor.column, anchor?.column ?? cursor.column);
    const keepBand = isRow
      ? anchor?.bandKind === "row" && index >= minRow && index <= maxRow
      : anchor?.bandKind === "column" && index >= minCol && index <= maxCol;
    const band = keepBand
      ? { start: { row: minRow, column: minCol }, end: { row: maxRow, column: maxCol } }
      : selectBand(isRow ? "row" : "column", index, false, headerEl);
    if (keepBand) headerEl.focus({ preventScroll: true });
    setHeaderMenu({
      kind: isRow ? "row" : "column",
      sheet: range.sheet,
      first: isRow ? band.start.row : band.start.column,
      last: isRow ? band.end.row : band.end.column,
      band,
      trigger: headerEl,
      point: pointer && (event.clientX || event.clientY) ? { x: event.clientX, y: event.clientY } : null,
    });
  }

  function openCellMenu(event, pointer) {
    if (!cellMenuAvailable) return;
    const cellEl = event.target.closest("td[data-address]");
    if (!cellEl || !grid.current?.contains(cellEl)) return;
    const raw = a1Cell(cellEl.dataset.address);
    if (!raw) return;
    const target = mergedOrigin(window.merges, raw);
    event.preventDefault();
    event.stopPropagation();
    setHeaderMenu(null);
    const inside = inRange(target.row, target.column);
    if (!inside) select(target, false, true);
    else current.current?.focus({ preventScroll: true });
    setCellMenu({
      sheet: range.sheet,
      target,
      trigger: inside ? (current.current ?? cellEl) : cellEl,
      point: pointer && (event.clientX || event.clientY) ? { x: event.clientX, y: event.clientY } : null,
    });
  }

  function endEdit(event = null, focusCell = true) {
    if (!draft) {
      if (focusCell) current.current?.focus();
      return;
    }
    formulaPoint.cancelNavigation();
    setReferenceViewport?.(null);
    setDraft(null);
    const point = event && moveInMergedSheet(event, draft.point, draft.dimensions);
    const request = focusCell ? { sheet: draft.sheet, opener: grid.current?.ownerDocument.activeElement } : null;
    if (draft.browsingSheets && focusCell && onReturnToSheet) {
      restoreFocus.current = request;
      onReturnToSheet(draft.sheet, point || draft.point);
    } else if (point && draft.sheet === range.sheet) {
      select(point, false, focusCell);
    } else {
      restoreFocus.current = request;
    }
  }

  function commitAddress(value) {
    const point = a1Cell(value.trim());
    if (!point) return;
    setNameInput(null);
    select(point);
  }

  function columnStyle(offset, span = 1) {
    if (!window.columnWidths) return undefined;
    let widthSum = 0;
    for (let step = 0; step < span; step++) {
      const col = start.column + offset + step;
      if (!hiddenColumns.has(col)) widthSum += window.columnWidths[offset + step] ?? 0;
    }
    const width = widthSum + "px";
    const frozen = start.column + offset < window.frozenCols;
    const style = { width, minWidth: width, maxWidth: width };
    if (frozen) {
      let leadingWidth = 0;
      for (let i = 0; i < offset; i++) {
        if (!hiddenColumns.has(start.column + i)) leadingWidth += window.columnWidths[i] ?? 0;
      }
      style.left = `calc(var(--taoffice-excel-row-gutter) + ${leadingWidth}px)`;
    }
    return style;
  }

  function columnFilter(column, filter = window.autoFilter) {
    const region = filter?.region;
    if (!editor.filter || !region || column < region.start.column || column > region.end.column) return null;
    const filtered = filter.columns.includes(column - region.start.column);
    const request = editor.filter.request;
    const expanded = request?.column === column && request.tableKey === filter.key;
    const name = (filtered ? label("已筛选列", "Filtered column") : label("筛选列", "Filter column")) + " "
      + columnName(column) + (filter.name ? " · " + filter.name : "");
    const disabled = editor.filter.disabled || !filter.editable;
    return <IconButton className="taomni-btn taoffice-excel-column-filter" label={name}
      hint={disabled && !filter.editable ? editor.filter.reason : name}
      aria-disabled={disabled || undefined} aria-haspopup="dialog" aria-expanded={expanded}
      aria-controls={expanded ? request.panelId : undefined} data-filtered={filtered}
      data-testid="taoffice-excel-column-filter" data-column={columnName(column)} data-table={filter.name}
      onClick={(event) => {
        event.stopPropagation();
        if (!disabled) editor.filter.open(column, event.currentTarget, filter.key);
      }}>
      {filtered ? <Filter size={13} aria-hidden="true" /> : <ChevronDown size={13} aria-hidden="true" />}
    </IconButton>;
  }

  const editProps = {
    type: draft?.type ?? selected?.editType,
    address: draft?.address ?? address,
    label, platform, onCancel: endEdit, formulaPoint: editing ? formulaPoint : undefined,
    onSave: () => { void editor.save().catch(() => {}); },
    onCommit(value, event, shouldRestoreFocus, relatedTarget) {
      const finish = (applied) => {
        if (applied) {
          endEdit(event, shouldRestoreFocus());
          const target = relatedTarget?.closest?.("td[data-address]");
          if (target && grid.current?.contains(target) && target.contains(target.ownerDocument.activeElement)) {
            const point = a1Cell(target.dataset.address);
            if (point) select(point, false, false);
          }
        }
        return applied;
      };
      if (value === draft.initialValue) return finish(true);
      const result = editor.apply(draft.sheet, draft.address, draft.original, value, draft.point);
      return result instanceof Promise ? result.then(finish) : finish(result);
    },
  };
  function updateDraft(value) {
    formulaPoint.cancelNavigation();
    setDraft((currentDraft) => currentDraft && { ...currentDraft, value, reference: null, caret: null });
  }
  const input = draft?.place === "cell" && <CellEdit {...editProps} value={draft.value} onChange={updateDraft} />;
  const formulaEditing = draft?.place === "formula";
  const showReferenceControl = active && draft?.type === "input" && draft.value.startsWith("=");

  return <>
    <div className="taoffice-excel-formula">
      {editor.formulaBar ? <input className="taomni-input taomni-mono taoffice-excel-name-box"
        ref={nameBox} data-testid="taoffice-excel-cell-address" aria-label={label("名称框", "Name box")}
        readOnly={editing} value={nameInput ?? draft?.address ?? address}
        onChange={(event) => setNameInput(event.target.value)} onBlur={() => setNameInput(null)}
        onKeyDown={(event) => {
          if (editing || event.nativeEvent.isComposing || event.keyCode === 229) return;
          if (event.key === "Enter") {
            event.preventDefault();
            commitAddress(event.currentTarget.value);
          } else if (event.key === "Escape") {
            event.preventDefault();
            setNameInput(null);
            current.current?.focus();
          }
        }} /> : <span className="taomni-mono" data-testid="taoffice-excel-cell-address">{address}</span>}
      {editor.formulaBar ? <CellEdit {...editProps} formula editing={formulaEditing}
        formulaPoint={formulaEditing ? formulaPoint : undefined}
        onCycleReference={showReferenceControl ? formulaPoint.cycle : undefined}
        editable={formulaEditing ? !editor.busy && !editor.saving : editable && !input} value={draft?.value ?? editInput}
        onStart={() => startEdit("formula")}
        onChange={formulaEditing ? updateDraft : (value) => startEdit("formula", value)} />
        : <input className="taomni-input" readOnly
        aria-label={label("单元格内容或公式", "Cell value or formula")}
        data-testid="taoffice-excel-formula" value={draft?.value ?? editInput} />}
      {!editor.formulaBar && editor.permitted && !editing && <button type="button" className="taomni-btn" disabled={!editable}
        title={label("编辑单元格 (F2)", "Edit cell (F2)")} data-testid="taoffice-excel-edit-cell" onClick={() => startEdit()}>{label("编辑单元格", "Edit cell")}</button>}
    </div>
    {(loadingSheet || referenceViewport && pending) && !projectionFailed
      && <p className="taoffice-excel-feedback" role="status">{label("正在读取工作表…", "Reading worksheet…")}</p>}
    {!loadingSheet && selected?.truncated && <p className="taoffice-excel-feedback" role="status">
      {label("单元格内容过长，查看器显示前 960 个字符。", "This cell preview shows the first 960 characters.")}
    </p>}
    {!loadingSheet && editor.permitted && selected?.tableMetadata && <p className="taoffice-excel-feedback" role="status" data-testid="taoffice-excel-table-readonly">
      {label("表格标题和汇总行是只读的。", "Table headers and totals rows are read-only.")}
    </p>}
    {clipboardError && <p role="alert">{label("无法复制，请再次按复制快捷键。", "Clipboard access failed. Try the copy shortcut again.")}</p>}
    <div className="taoffice-excel-grid" hidden={loadingSheet}>
      <table role="grid" aria-label={label("工作表单元格", "Worksheet cells")} aria-busy={pending}
        data-sheet={range.sheet} data-gridlines={window.gridlines}
        {...formulaPoint.pointerEvents}
        aria-rowcount={window.rows + 1} aria-colcount={window.columns + 1} aria-readonly={!editor.permitted} aria-multiselectable="true"
        style={window.columnWidths && { width: `calc(var(--taoffice-excel-row-gutter) + ${displayColumns.reduce((total, col) => total + (window.columnWidths[col - start.column] ?? 0), 0)}px)` }}
        tabIndex={-1} onKeyDown={onGridKey} onContextMenu={(event) => {
          if (event.target.closest("th[data-row-index], th[data-col-index]")) openHeaderMenu(event, true);
          else openCellMenu(event, true);
        }} onCopy={(event) => {
          if (!editing && active && !pending && editor.copy) {
            editor.copy(event, tsv(cells, anchor ?? cursor, cursor), cells, anchor ?? cursor, cursor);
          }
        }} onCut={(event) => {
          if (!editing && active && !pending && editor.cut) {
            editor.cut(event, tsv(cells, anchor ?? cursor, cursor), cells, anchor ?? cursor, cursor);
          }
        }} onPaste={(event) => {
          if (editing || !active || pending || !editor.paste) return;
          event.preventDefault();
          void editor.paste(range.sheet, cursor, event);
        }} onBlur={(event) => {
          if (event.relatedTarget && !event.currentTarget.contains(event.relatedTarget)) restoreFocus.current = null;
        }} ref={grid} data-testid="taoffice-excel-grid">
        <thead><tr aria-rowindex={1}><th aria-colindex={1} aria-label={label("行号", "Row number")} />
          {displayColumns.map((column) => {
            const offset = column - start.column;
            return <th key={column} scope="col" tabIndex={-1} style={columnStyle(offset)}
              data-testid="taoffice-excel-column-header" data-column={columnName(column)} data-col-index={column}
              data-frozen-column={column < window.frozenCols || undefined} aria-colindex={column + 2}
              data-active-header={inRange(cursor.row, column) || undefined}
              onClick={(event) => {
                if (editing || event.target.closest("button")) return;
                selectBand("column", column, event.shiftKey);
              }}>
              <div className="taoffice-excel-column-title">{columnName(column)}{columnFilter(column)}</div>
            </th>;
          })}</tr></thead>
        <tbody>{displayRows.map((row, rowOffset) => {
          const height = window.rowHeights?.[row - start.row];
          return <tr key={row} aria-rowindex={row + 2} data-frozen-row={row < window.frozenRows || undefined}
            style={height > 24 ? { height: `max(var(--taoffice-excel-row-height), ${height}px)` } : undefined}>
            <th scope="row" tabIndex={-1} aria-colindex={1} data-testid="taoffice-excel-row-header"
              data-row={row + 1} data-row-index={row}
              data-active-header={inRange(row, cursor.column) || undefined}
              onClick={(event) => {
                if (editing) return;
                selectBand("row", row, event.shiftKey);
              }}>{row + 1}</th>
            {displayColumns.map((column) => {
              const columnOffset = column - start.column;
              const key = cellKey(row, column);
              const merge = mergedRangeAt(window.merges, { row, column });
              const firstRow = merge && Math.max(merge.start.row, displayRows[0]);
              const firstColumn = merge && Math.max(merge.start.col, displayColumns[0]);
              if (merge && (row !== firstRow || column !== firstColumn)) return null;
              const span = merge ? displayColumns.filter((visible) => visible >= column && visible <= merge.end.col).length : 1;
              const rowSpan = merge && displayRows.filter((visible) => visible >= row && visible <= merge.end.row).length;
              const cell = cells.get(key);
              const format = cell?.style;
              const borders = format?.borders;
              const borderEdges = borders && Object.keys(borders).filter((side) => borders[side]).join(" ");
              const focused = row === activeRow && column === activeColumn;
              const editTarget = editing && draft.sheet === range.sheet && draft.point.row === row && draft.point.column === column;
              const referenced = bounds && row >= bounds.start.row && row <= bounds.end.row
                && column >= bounds.start.column && column <= bounds.end.column;
              const table = window.tableFilters?.find(({ region }) => region
                && row === region.start.row && column >= region.start.column && column <= region.end.column);
              const centered = !merge && !table && !editTarget && cell?.centerAcross;
              return <td key={key} role="gridcell" aria-colindex={column + 2} colSpan={span > 1 ? span : undefined}
                rowSpan={rowSpan > 1 ? rowSpan : undefined}
                style={format ? {
                  ...columnStyle(columnOffset, span),
                  backgroundColor: format.paper,
                  color: format.ink,
                  fontFamily: format.fontFamily,
                  fontSize: format.fontSize ? `${format.fontSize}pt` : undefined,
                  fontWeight: format.bold ? 700 : undefined,
                  fontStyle: format.italic ? "italic" : undefined,
                  textDecorationLine: [format.underline && "underline", format.strikethrough && "line-through"].filter(Boolean).join(" ") || undefined,
                  textDecorationStyle: format.underlineStyle?.startsWith("double") && !format.strikethrough ? "double" : undefined,
                  ...workbookBorderStyles(borders, cells.get(cellKey(row, column - 1))?.style?.borders,
                    cells.get(cellKey(displayRows[rowOffset - 1], column))?.style?.borders),
                } : columnStyle(columnOffset, span)}
                data-frozen-column={column < window.frozenCols || undefined}
                aria-readonly={!editor.permitted || !cell?.editType}
                aria-selected={inRange(row, column)} tabIndex={focused ? 0 : -1} ref={focused ? current : null}
                data-testid="taoffice-excel-cell" data-address={`${columnName(column)}${row + 1}`}
                data-cell-type={cell?.typedValue?.kind ?? cell?.editType}
                data-formula-editing={editTarget && formulaEditing || undefined}
                data-formula-reference={referenced || undefined}
                data-reference-top={referenced && row === bounds.start.row || undefined}
                data-reference-bottom={referenced && row === bounds.end.row || undefined}
                data-reference-left={referenced && column === bounds.start.column || undefined}
                data-reference-right={referenced && column === bounds.end.column || undefined}
                data-horizontal-alignment={format?.horizontalAlignment}
                data-vertical-alignment={format?.verticalAlignment}
                data-bold={format?.bold || undefined}
                data-italic={format?.italic || undefined}
                data-underline={format?.underline || undefined}
                data-strikethrough={format?.strikethrough || undefined}
                data-wrap={format?.textWrapping === "wrap" || undefined}
                data-border-edges={borderEdges}
                data-cut-cell={inCutRange(row, column) || undefined}
                title={cell?.value}
                onClick={(event) => {
                  if (editing) {
                    if (!focused && !formulaEditing) current.current?.querySelector("input")?.focus();
                    return;
                  }
                  select({ row, column }, event.shiftKey);
                }}
                onDoubleClick={() => {
                  if (!editing && focused && editable) startEdit();
                }}>
                {table ? <div className="taoffice-excel-column-title">{cell?.value}{columnFilter(column, table)}</div>
                  : editTarget ? input || draft.value : centered
                    ? <span className="taoffice-excel-center-clip"><span aria-hidden={centered.origin !== column || undefined}
                      className="taoffice-excel-center-label" style={{ width: centered.width, marginInlineStart: -centered.offset }}>
                      {centered.text}</span></span> : cell?.value}
              </td>;
            })}
          </tr>;
        })}</tbody>
      </table>
      {!!window.pictures?.length && <WorksheetPictures pictures={window.pictures} />}
      {!!window.charts?.length && <WorkbookChartLayer charts={window.charts} label={label} />}
    </div>
    {menuOpen && <WorksheetCellMenu request={cellMenu} close={() => setCellMenu(null)} label={label} platform={platform}
      commands={{
        pending,
        canEdit: editor.contextMenu.canEdit,
        canFilter: editor.contextMenu.canFilter,
        filtered: editor.contextMenu.filtered,
        focusActiveCell: () => current.current?.focus({ preventScroll: true }),
        copy: () => editor.contextMenu.copy(tsv(cells, anchor ?? cursor, cursor), cells, anchor ?? cursor, cursor),
        cut: () => editor.contextMenu.cut(tsv(cells, anchor ?? cursor, cursor), cells, anchor ?? cursor, cursor),
        paste: () => { void editor.contextMenu.paste(range.sheet, cursor); },
        clear: clearSelection,
        toggleFilter: editor.contextMenu.toggleFilter,
        openSort: editor.contextMenu.openSort,
      }} />}
    {headerMenuOpen && <WorksheetHeaderMenu request={headerMenu} close={() => setHeaderMenu(null)} label={label} platform={platform}
      commands={{
        pending,
        canEdit: editor.headerMenu.canEdit,
        canUnhide: headerMenu.kind === "row" ? window.hiddenRows?.length > 0 : window.hiddenColumns?.length > 0,
        focusActiveCell: () => current.current?.focus({ preventScroll: true }),
        copy: () => editor.contextMenu.copy(tsv(cells, headerMenu.band.start, headerMenu.band.end), cells, headerMenu.band.start, headerMenu.band.end, headerMenu.kind),
        cut: () => editor.contextMenu.cut(tsv(cells, headerMenu.band.start, headerMenu.band.end), cells, headerMenu.band.start, headerMenu.band.end, headerMenu.kind),
        paste: () => { void editor.contextMenu.paste(range.sheet, headerMenu.band.start); },
        clear: () => { void editor.headerMenu.clear(headerMenu.kind, headerMenu.first, headerMenu.last); },
        insertBefore: () => editor.headerMenu.mutate(
          headerMenu.kind === "row" ? "insertRows" : "insertCols", headerMenu.first, headerMenu.last - headerMenu.first + 1),
        insertAfter: () => editor.headerMenu.mutate(
          headerMenu.kind === "row" ? "insertRows" : "insertCols", headerMenu.last + 1, headerMenu.last - headerMenu.first + 1),
        remove: () => editor.headerMenu.mutate(
          headerMenu.kind === "row" ? "deleteRows" : "deleteCols", headerMenu.first, headerMenu.last - headerMenu.first + 1),
        hide: () => {
          const indices = Array.from({ length: headerMenu.last - headerMenu.first + 1 }, (_, i) => headerMenu.first + i);
          if (headerMenu.kind === "row") editor.headerMenu.hideRows(indices, true);
          else editor.headerMenu.hideColumns(indices, true);
        },
        unhide: () => {
          if (headerMenu.kind === "row") editor.headerMenu.hideRows(window.hiddenRows ?? [], false);
          else editor.headerMenu.hideColumns(window.hiddenColumns ?? [], false);
        },
        openSize: (opener) => {
          const initial = headerMenu.kind === "row"
            ? Math.round(((window.rowHeights?.[headerMenu.first - start.row] ?? 20) * 72) / 96) || 15
            : undefined;
          editor.headerMenu.openSize(headerMenu.kind, headerMenu.first, headerMenu.last, initial, opener);
        },
      }} />}
    <footer className="taoffice-excel-pages" hidden={loadingSheet} aria-label={label("工作表页面", "Worksheet pages")}>
      <button className="taomni-btn" type="button" disabled={pending || !!referenceViewport || start.row === 0}
        onClick={() => move({ row: Math.max(0, start.row - ROWS), column: cursor.column })}>{label("上一组行", "Previous rows")}</button>
      <button className="taomni-btn" type="button" disabled={pending || !!referenceViewport || start.row + ROWS >= window.rows}
        onClick={() => move({ row: start.row + ROWS, column: cursor.column })}>{label("下一组行", "Next rows")}</button>
      <button className="taomni-btn" type="button" disabled={pending || !!referenceViewport || start.column === 0}
        onClick={() => move({ row: cursor.row, column: Math.max(0, start.column - COLUMNS) })}>{label("上一组列", "Previous columns")}</button>
      <button className="taomni-btn" type="button" disabled={pending || !!referenceViewport || start.column + COLUMNS >= window.columns}
        onClick={() => move({ row: cursor.row, column: start.column + COLUMNS })}>{label("下一组列", "Next columns")}</button>
    </footer>
  </>;
}
