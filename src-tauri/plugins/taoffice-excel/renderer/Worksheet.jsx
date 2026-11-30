import { ChevronDown, Filter } from "lucide-react";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton";
import { cellKey, columnName, COLUMNS, ROWS, moveInSheet, tsv } from "./workbook.js";
import { excelEditKey } from "./workbookEdits.js";
import { CellEdit } from "./CellEdit.jsx";
import { WorkbookChartLayer } from "./WorkbookChart.jsx";

const { React } = globalThis.__taomniHost;
const { useLayoutEffect, useMemo, useRef, useState } = React;

export function Worksheet({ range, cursor, move, active, pending, label, platform, editor, located }) {
  const { window, start } = range;
  const current = useRef(null);
  const grid = useRef(null);
  const restoreFocus = useRef(false);
  const [anchor, setAnchor] = useState(null);
  const [clipboardError, setClipboardError] = useState(false);
  const [draft, setDraft] = useState(null);
  const [nameInput, setNameInput] = useState(null);
  const [editPlace, setEditPlace] = useState("cell");
  const editing = draft !== null;
  const cells = useMemo(() => new Map(window.cells.map((cell) => {
    const address = columnName(cell.column) + (cell.row + 1);
    const edit = editor.edits.get(excelEditKey(range.sheet, address));
    return [cellKey(cell.row, cell.column), edit ? { ...cell, original: cell.value, value: edit.value } : cell];
  })), [window, range.sheet, editor.edits]);
  const selected = cells.get(cellKey(cursor.row, cursor.column));
  const address = columnName(cursor.column) + (cursor.row + 1);
  const editable = editor.permitted && !editor.saving && !pending && !!selected?.editType;
  const editInput = selected?.input ?? selected?.value ?? "";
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

  function select(next, extend = false) {
    const inWindow = next.row >= start.row && next.row < start.row + rowCount
      && next.column >= start.column && next.column < start.column + columnCount;
    setAnchor(extend && inWindow ? (anchor ?? cursor) : null);
    restoreFocus.current = true;
    if (!inWindow) grid.current?.focus();
    editor.onSelect?.(extend && inWindow ? (anchor ?? cursor) : next, next);
    move(next);
  }

  function startEdit(place = "cell") {
    setEditPlace(place);
    setDraft(editInput);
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
    restoreFocus.current = focusCell;
    setDraft(null);
    if (event) select(moveInSheet(event, cursor, window));
  }

  function commitAddress(value) {
    const match = /^([a-z]{1,3})([1-9][0-9]{0,6})$/i.exec(value.trim());
    if (!match) return;
    const column = [...match[1].toUpperCase()].reduce((value, char) => value * 26 + char.charCodeAt(0) - 64, 0) - 1;
    const row = Number(match[2]) - 1;
    if (column >= 16384 || row >= 1048576) return;
    setNameInput(null);
    select({ row, column });
  }

  function columnStyle(offset) {
    if (!window.columnWidths) return undefined;
    const width = window.columnWidths[offset] + "px";
    const frozen = start.column + offset < window.frozenCols;
    const style = { width, minWidth: width, maxWidth: width };
    if (frozen) style.left = `calc(6ch + ${window.columnWidths.slice(0, offset).reduce((total, value) => total + value, 0)}px)`;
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

  const input = editing && editable && <CellEdit key={address} type={selected.editType} address={address}
    value={draft} onChange={setDraft} label={label} platform={platform} onCancel={endEdit}
    onSave={() => { void editor.save().catch(() => {}); }}
    onCommit={(value, event, focusCell) => {
      const finish = (applied) => {
        if (applied) endEdit(event, focusCell);
        return applied;
      };
      const result = editor.apply(range.sheet, address, selected.original ?? selected.value, value);
      return result instanceof Promise ? result.then(finish) : finish(result);
    }} />;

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
      {editing && editPlace === "formula" ? input : <input className="taomni-input" readOnly
        aria-label={label("单元格内容或公式", "Cell value or formula")}
        data-testid="taoffice-excel-formula" value={draft ?? (selected?.formula ? `=${selected.formula}` : (selected?.value ?? ""))}
        onDoubleClick={() => { if (editor.formulaBar && editable && !editing) startEdit("formula"); }}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing || event.keyCode === 229) return;
          if (editor.formulaBar && editable && !editing && (event.key === "Enter" || event.key === "F2")) {
            event.preventDefault();
            startEdit("formula");
          }
        }} />}
      {editor.permitted && !editing && <button type="button" className="taomni-btn" disabled={!editable}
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
              data-frozen-column={column < window.frozenCols || undefined} aria-colindex={column + 2}>
              <div className="taoffice-excel-column-title">{columnName(column)}{columnFilter(column)}</div>
            </th>;
          })}</tr></thead>
        <tbody>{displayRows.map((row) => {
          return <tr key={row} aria-rowindex={row + 2} data-frozen-row={row < window.frozenRows || undefined}>
            <th scope="row" aria-colindex={1}>{row + 1}</th>
            {Array.from({ length: columnCount }, (_, columnOffset) => {
              const column = start.column + columnOffset;
              const key = cellKey(row, column);
              const focused = row === activeRow && column === cursor.column;
              const table = window.tableFilters?.find(({ region }) => region
                && row === region.start.row && column >= region.start.column && column <= region.end.column);
              return <td key={key} role="gridcell" aria-colindex={column + 2}
                style={columnStyle(columnOffset)} data-frozen-column={column < window.frozenCols || undefined}
                aria-readonly={!editor.permitted || !cells.get(key)?.editType}
                aria-selected={inRange(row, column)} tabIndex={focused ? 0 : -1} ref={focused ? current : null}
                data-testid="taoffice-excel-cell" data-address={`${columnName(column)}${row + 1}`}
                title={cells.get(key)?.value}
                onClick={(event) => {
                  if (editing) {
                    if (!focused) current.current?.querySelector("input")?.focus();
                    return;
                  }
                  select({ row, column }, event.shiftKey);
                }}
                onDoubleClick={() => {
                  if (focused && editable) startEdit();
                }}>
                {table ? <div className="taoffice-excel-column-title">{cells.get(key)?.value}{columnFilter(column, table)}</div>
                  : focused && editPlace === "cell" && input ? input : cells.get(key)?.value}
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
