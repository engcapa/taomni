import { ChevronDown, Filter } from "lucide-react";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton";
import { cellKey, columnName, COLUMNS, ROWS, moveInSheet, tsv } from "./workbook.js";
import { excelEditKey } from "./workbookEdits.js";
import { CellEdit } from "./CellEdit.jsx";
import { WorkbookChartLayer } from "./WorkbookChart.jsx";

const { React } = globalThis.__taomniHost;
const { useLayoutEffect, useMemo, useRef, useState } = React;

function pointForAddress(value) {
  const match = /^([a-z]{1,3})([1-9][0-9]{0,6})$/i.exec(value.trim());
  if (!match) return null;
  const column = [...match[1].toUpperCase()].reduce((value, char) => value * 26 + char.charCodeAt(0) - 64, 0) - 1;
  const row = Number(match[2]) - 1;
  return column < 16384 && row < 1048576 ? { row, column } : null;
}

export function Worksheet({ range, cursor, move, active, pending, label, platform, editor, located }) {
  const { window, start } = range;
  const current = useRef(null);
  const grid = useRef(null);
  const restoreFocus = useRef(false);
  const [anchor, setAnchor] = useState(null);
  const [clipboardError, setClipboardError] = useState(false);
  const [draft, setDraft] = useState(null);
  const [nameInput, setNameInput] = useState(null);
  const editing = draft !== null;
  const cells = useMemo(() => new Map(window.cells.map((cell) => {
    const address = columnName(cell.column) + (cell.row + 1);
    const edit = editor.edits.get(excelEditKey(range.sheet, address));
    return [cellKey(cell.row, cell.column), edit ? { ...cell, original: cell.value, value: edit.value } : cell];
  })), [window, range.sheet, editor.edits]);
  const selected = cells.get(cellKey(cursor.row, cursor.column));
  const address = columnName(cursor.column) + (cursor.row + 1);
  const editable = editor.permitted && !editor.saving && !editor.busy && !pending && !!selected?.editType;
  const editInput = selected?.formula ? "=" + selected.formula : selected?.input ?? selected?.value ?? "";
  const rowCount = Math.min(ROWS, window.rows - start.row);
  const columnCount = Math.min(COLUMNS, window.columns - start.column);
  const hiddenRows = new Set(window.hiddenRows);
  const displayRows = Array.from({ length: rowCount }, (_, offset) => start.row + offset)
    .filter((row) => !hiddenRows.has(row));
  const activeRow = hiddenRows.has(cursor.row) ? (displayRows.find((row) => row > cursor.row) ?? displayRows.at(-1)) : cursor.row;

  useLayoutEffect(() => {
    if (active && !pending && activeRow !== undefined && activeRow !== cursor.row) {
      setAnchor(null);
      editor.onSelect?.({ row: activeRow, column: cursor.column });
      move({ row: activeRow, column: cursor.column });
    }
  }, [active, activeRow, cursor, editor, move, pending]);

  useLayoutEffect(() => {
    if (active && current.current && restoreFocus.current) {
      current.current.focus();
      restoreFocus.current = false;
    }
  }, [cursor, range, active, editing]);

  useLayoutEffect(() => {
    if (!located || !active || pending || located !== cursor) return;
    setAnchor(null);
    current.current?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [located, cursor, active, pending]);

  function select(next, extend = false, focus = true) {
    const inWindow = next.row >= start.row && next.row < start.row + rowCount
      && next.column >= start.column && next.column < start.column + columnCount;
    setAnchor(extend && inWindow ? (anchor ?? cursor) : null);
    restoreFocus.current = focus;
    if (focus && !inWindow) grid.current?.focus();
    editor.onSelect?.(extend && inWindow ? (anchor ?? cursor) : next, next);
    move(next);
  }

  function startEdit(place = "cell", value = editInput) {
    setDraft({ place, value, point: cursor, address, original: selected.original ?? selected.value,
      initialValue: editInput, type: selected.editType });
  }

  function onGridKey(event) {
    if (editing || !active || pending || event.nativeEvent.isComposing || event.keyCode === 229
      || event.altKey || event.target.closest("button")) return;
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
      void editor.clear(range.sheet, anchor ?? cursor, cursor);
      return;
    }
    if (event.key === "Tab" || (event.key === "Enter" && (event.ctrlKey || event.metaKey))) return;
    const next = moveInSheet(event, cursor, window);
    if (!next) return;
    event.preventDefault();
    event.stopPropagation();
    select(next, event.shiftKey && event.key !== "Enter");
  }

  const inRange = (row, column) => row >= Math.min(cursor.row, anchor?.row ?? cursor.row)
    && row <= Math.max(cursor.row, anchor?.row ?? cursor.row)
    && column >= Math.min(cursor.column, anchor?.column ?? cursor.column)
    && column <= Math.max(cursor.column, anchor?.column ?? cursor.column);

  function endEdit(event = null, focusCell = true) {
    if (!draft) {
      if (focusCell) current.current?.focus();
      return;
    }
    restoreFocus.current = focusCell;
    setDraft(null);
    if (event) select(moveInSheet(event, draft.point, window), false, focusCell);
  }

  function commitAddress(value) {
    const point = pointForAddress(value);
    if (!point) return;
    setNameInput(null);
    select(point);
  }

  function columnStyle(offset) {
    if (!window.columnWidths) return undefined;
    const width = window.columnWidths[offset] + "px";
    const frozen = start.column + offset < window.frozenCols;
    const style = { width, minWidth: width, maxWidth: width };
    if (frozen) {
      const leadingWidth = window.columnWidths.slice(0, offset).reduce((total, value) => total + value, 0);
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
    label, platform, onCancel: endEdit,
    onSave: () => { void editor.save().catch(() => {}); },
    onCommit(value, event, shouldRestoreFocus, relatedTarget) {
      const finish = (applied) => {
        if (applied) {
          endEdit(event, shouldRestoreFocus());
          const target = relatedTarget?.closest?.("td[data-address]");
          if (target && grid.current?.contains(target) && target.contains(target.ownerDocument.activeElement)) {
            const point = pointForAddress(target.dataset.address);
            if (point) select(point, false, false);
          }
        }
        return applied;
      };
      if (value === draft.initialValue) return finish(true);
      const result = editor.apply(range.sheet, draft.address, draft.original, value, draft.point);
      return result instanceof Promise ? result.then(finish) : finish(result);
    },
  };
  const updateDraft = (value) => setDraft((currentDraft) => currentDraft && { ...currentDraft, value });
  const input = draft?.place === "cell" && <CellEdit {...editProps} value={draft.value} onChange={updateDraft} />;
  const formulaEditing = draft?.place === "formula";

  return <>
    <div className="taoffice-excel-formula">
      {editor.formulaBar ? <input className="taomni-input taomni-mono taoffice-excel-name-box"
        data-testid="taoffice-excel-cell-address" aria-label={label("名称框", "Name box")}
        value={nameInput ?? address} onChange={(event) => setNameInput(event.target.value)} onBlur={() => setNameInput(null)}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing || event.keyCode === 229) return;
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
        editable={editable && !input} value={draft?.value ?? editInput}
        onStart={() => startEdit("formula")}
        onChange={formulaEditing ? updateDraft : (value) => startEdit("formula", value)} />
        : <input className="taomni-input" readOnly
        aria-label={label("单元格内容或公式", "Cell value or formula")}
        data-testid="taoffice-excel-formula" value={draft?.value ?? editInput} />}
      {!editor.formulaBar && editor.permitted && !editing && <button type="button" className="taomni-btn" disabled={!editable}
        title={label("编辑单元格 (F2)", "Edit cell (F2)")} data-testid="taoffice-excel-edit-cell" onClick={() => startEdit()}>{label("编辑单元格", "Edit cell")}</button>}
    </div>
    {selected?.truncated && <p className="taoffice-excel-feedback" role="status">
      {label("单元格内容过长，查看器显示前 960 个字符。", "This cell preview shows the first 960 characters.")}
    </p>}
    {editor.permitted && selected?.tableMetadata && <p className="taoffice-excel-feedback" role="status" data-testid="taoffice-excel-table-readonly">
      {label("表格标题和汇总行是只读的。", "Table headers and totals rows are read-only.")}
    </p>}
    {clipboardError && <p role="alert">{label("无法复制，请再次按复制快捷键。", "Clipboard access failed. Try the copy shortcut again.")}</p>}
    <div className="taoffice-excel-grid">
      <table role="grid" aria-label={label("工作表单元格", "Worksheet cells")} aria-busy={pending}
        aria-rowcount={window.rows + 1} aria-colcount={window.columns + 1} aria-readonly={!editor.permitted} aria-multiselectable="true"
        style={window.columnWidths && { width: `calc(var(--taoffice-excel-row-gutter) + ${window.columnWidths.reduce((total, width) => total + width, 0)}px)` }}
        tabIndex={-1} onKeyDown={onGridKey} onCopy={(event) => {
          if (!editing && active && !pending && editor.copy) {
            editor.copy(event, tsv(cells, anchor ?? cursor, cursor), cells, anchor ?? cursor, cursor);
          }
        }} onPaste={(event) => {
          if (editing || !active || pending || !editor.paste) return;
          event.preventDefault();
          void editor.paste(range.sheet, cursor, event);
        }} onBlur={(event) => {
          if (event.relatedTarget && !event.currentTarget.contains(event.relatedTarget)) restoreFocus.current = false;
        }} ref={grid} data-testid="taoffice-excel-grid">
        <thead><tr aria-rowindex={1}><th aria-colindex={1} aria-label={label("行号", "Row number")} />
          {Array.from({ length: columnCount }, (_, offset) => {
            const column = start.column + offset;
            return <th key={column} scope="col" style={columnStyle(offset)}
              data-frozen-column={column < window.frozenCols || undefined} aria-colindex={column + 2}
              data-active-header={inRange(cursor.row, column) || undefined}>
              <div className="taoffice-excel-column-title">{columnName(column)}{columnFilter(column)}</div>
            </th>;
          })}</tr></thead>
        <tbody>{displayRows.map((row) => {
          return <tr key={row} aria-rowindex={row + 2} data-frozen-row={row < window.frozenRows || undefined}>
            <th scope="row" aria-colindex={1} data-active-header={inRange(row, cursor.column) || undefined}>{row + 1}</th>
            {Array.from({ length: columnCount }, (_, columnOffset) => {
              const column = start.column + columnOffset;
              const key = cellKey(row, column);
              const cell = cells.get(key);
              const format = cell?.style;
              const focused = row === activeRow && column === cursor.column;
              const table = window.tableFilters?.find(({ region }) => region
                && row === region.start.row && column >= region.start.column && column <= region.end.column);
              return <td key={key} role="gridcell" aria-colindex={column + 2}
                style={format ? {
                  ...columnStyle(columnOffset),
                  backgroundColor: format.paper,
                  color: format.ink,
                } : columnStyle(columnOffset)}
                data-frozen-column={column < window.frozenCols || undefined}
                aria-readonly={!editor.permitted || !cell?.editType}
                aria-selected={inRange(row, column)} tabIndex={focused ? 0 : -1} ref={focused ? current : null}
                data-testid="taoffice-excel-cell" data-address={`${columnName(column)}${row + 1}`}
                data-cell-type={cell?.typedValue?.kind ?? cell?.editType}
                data-formula-editing={focused && formulaEditing || undefined}
                data-horizontal-alignment={format?.horizontalAlignment}
                title={cell?.value}
                onClick={(event) => {
                  if (editing) {
                    if (!focused && !formulaEditing) current.current?.querySelector("input")?.focus();
                    return;
                  }
                  select({ row, column }, event.shiftKey);
                }}
                onDoubleClick={() => {
                  if (focused && editable) startEdit();
                }}>
                {table ? <div className="taoffice-excel-column-title">{cell?.value}{columnFilter(column, table)}</div>
                  : focused && editing ? input || draft.value : cell?.value}
              </td>;
            })}
          </tr>;
        })}</tbody>
      </table>
      {!!window.charts?.length && <WorkbookChartLayer charts={window.charts} label={label} />}
    </div>
    <footer className="taoffice-excel-pages" aria-label={label("工作表页面", "Worksheet pages")}>
      <button className="taomni-btn" type="button" disabled={pending || start.row === 0}
        onClick={() => move({ row: Math.max(0, start.row - ROWS), column: cursor.column })}>{label("上一组行", "Previous rows")}</button>
      <button className="taomni-btn" type="button" disabled={pending || start.row + ROWS >= window.rows}
        onClick={() => move({ row: start.row + ROWS, column: cursor.column })}>{label("下一组行", "Next rows")}</button>
      <button className="taomni-btn" type="button" disabled={pending || start.column === 0}
        onClick={() => move({ row: cursor.row, column: Math.max(0, start.column - COLUMNS) })}>{label("上一组列", "Previous columns")}</button>
      <button className="taomni-btn" type="button" disabled={pending || start.column + COLUMNS >= window.columns}
        onClick={() => move({ row: cursor.row, column: start.column + COLUMNS })}>{label("下一组列", "Next columns")}</button>
    </footer>
  </>;
}
