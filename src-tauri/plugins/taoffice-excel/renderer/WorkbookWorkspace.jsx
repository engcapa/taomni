import { fromTsv } from "@betteroffice/xlsx/headless";
import { ArrowDownUp, ChartColumn, ListFilter, Plus, RefreshCw, Replace, Search, Table2, TableProperties } from "lucide-react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton";
import { SectionTabs, sectionTab } from "../../../crates/taomni-plugin-api/frontend/ui/SectionTabs";
import { DocumentRibbon, documentHistoryShortcut } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentRibbon.jsx";
import { DocumentSaveConflict } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentSaveConflict.jsx";
import { Worksheet } from "./Worksheet.jsx";
import { cellKey, COLUMNS, ROWS } from "./workbook.js";
import { useWorkbookSession } from "./useWorkbookSession.js";
import { WorkbookSelectionStatus } from "./WorkbookSelectionStatus.jsx";
import { WorkbookFindDialog } from "./WorkbookFindDialog.jsx";
import { WorkbookColumnFilter } from "./WorkbookColumnFilter.jsx";
import { WorkbookSortPopover } from "./WorkbookSortPopover.jsx";
import { WorkbookTableDialog } from "./WorkbookTableDialog.jsx";
import { WorkbookPivotDialog } from "./WorkbookPivotDialog.jsx";
import { includesWorkbookPoint } from "./workbookPivots.js";
import { defaultWorkbookStyleActions, WorkbookAlignment, WorkbookDecimalButtons, WorkbookFontControls,
  WorkbookStyleButtons, WorkbookStyleMenu } from "./WorkbookFormatRibbon.jsx";
import { selectionMerged } from "./workbookMerge.js";
import { defaultWorkbookBorderLine, workbookSelectionStyle } from "./workbookStyles.js";
import { WorksheetTabName } from "./WorksheetTabName.jsx";
import { WorksheetTabMenu, worksheetTabMenuAvailable } from "./WorksheetTabMenu.jsx";
import { WorksheetDimensionDialog, WorksheetRenameDialog } from "./WorksheetDialogs.jsx";

const { React } = globalThis.__taomniHost;
const EMPTY_EDITS = new Map();
const ORIGIN = { row: 0, column: 0 };
const fontShortcuts = new Map([["b", "bold"], ["i", "italic"], ["u", "underline"]]);

export function WorkbookWorkspace({ session, source, active, label }) {
  const id = React.useId();
  const cursors = React.useRef(new Map());
  const clipboard = React.useRef(null);
  const sheetNavigation = React.useRef(null);
  const focusNewSheet = React.useRef(null);
  const [sheetIndex, setSheetIndex] = React.useState(0);
  const [cursor, setCursor] = React.useState(ORIGIN);
  const [referenceViewport, setReferenceViewport] = React.useState(null);
  const [selection, setSelection] = React.useState(null);
  const [columnWidth, setColumnWidth] = React.useState("12");
  const [range, setRange] = React.useState(null);
  const [projectionError, setProjectionError] = React.useState("");
  const [find, setFind] = React.useState(null);
  const [filterRequest, setFilterRequest] = React.useState(null);
  const [sortRequest, setSortRequest] = React.useState(null);
  const [tableRequest, setTableRequest] = React.useState(null);
  const [tableResult, setTableResult] = React.useState(null);
  const [pivotRequest, setPivotRequest] = React.useState(null);
  const [pivotResult, setPivotResult] = React.useState(null);
  const [located, setLocated] = React.useState(null);
  const [styleRequest, setStyleRequest] = React.useState(null);
  const [styleActions, setStyleActions] = React.useState(defaultWorkbookStyleActions);
  const [borderLine, setBorderLine] = React.useState(defaultWorkbookBorderLine);
  const [cutRange, setCutRange] = React.useState(null);
  const [sheetMenu, setSheetMenu] = React.useState(null);
  const [dimensionRequest, setDimensionRequest] = React.useState(null);
  const [inlineName, setInlineName] = React.useState(null);
  const [renameRequest, setRenameRequest] = React.useState(null);
  const editor = useWorkbookSession(session, source);
  const sheets = editor.sheets ?? session.sheets;
  const activeSheetIndex = Math.min(sheetIndex, Math.max(0, sheets.length - 1));
  const sheet = sheets[activeSheetIndex];
  const pointing = referenceViewport !== null;
  const viewport = referenceViewport ?? cursor;
  const row = Math.floor(viewport.row / ROWS) * ROWS;
  const column = Math.floor(viewport.column / COLUMNS) * COLUMNS;
  const pending = range?.sheet !== sheet.sheetId || range?.start.row !== row || range?.start.column !== column
    || range?.pointing !== pointing || range?.window.revision !== editor.revision;
  const visible = range?.sheet === sheet.sheetId ? range : null;

  React.useLayoutEffect(() => {
    let current = true;
    setProjectionError("");
    void session.call("view", { sheetId: sheet.sheetId, row, column, pointing }).then((window) => {
      if (current) setRange({ sheet: sheet.sheetId, start: { row, column }, window, pointing });
    }).catch((failure) => {
      if (current) setProjectionError(failure.message);
    });
    return () => { current = false; };
  }, [session, sheet.sheetId, row, column, pointing, editor.revision]);

  function chooseSheet(index, point = null) {
    if (index < 0 || index >= sheets.length || (index === activeSheetIndex && !point)) return;
    if (!point) sheetNavigation.current?.switchSheet();
    if (index !== activeSheetIndex) cursors.current.set(activeSheetIndex, cursor);
    setReferenceViewport(null);
    setSheetIndex(index);
    setCursor(point ?? cursors.current.get(index) ?? ORIGIN);
    setSelection(null);
    setFilterRequest(null);
    setSortRequest(null);
    setTableRequest(null);
    setPivotRequest(null);
    setStyleRequest(null);
    setSheetMenu(null);
    setLocated(null);
  }

  React.useEffect(() => {
    if (!active) {
      setFilterRequest(null);
      setSortRequest(null);
      setTableRequest(null);
      setPivotRequest(null);
      setStyleRequest(null);
      setSheetMenu(null);
      setDimensionRequest(null);
      setRenameRequest(null);
      setInlineName(null);
    }
  }, [active]);

  function closeFilter(restoreFocus) {
    const opener = filterRequest?.opener;
    setFilterRequest(null);
    if (restoreFocus && opener?.isConnected) opener.focus({ preventScroll: true });
  }

  function closeSort(restoreFocus) {
    setSortRequest(null);
    if (restoreFocus && sortRequest?.opener.isConnected) sortRequest.opener.focus({ preventScroll: true });
  }

  const showConflict = !!source.openDiskVersion && editor.error.startsWith("conflict:");
  const permitted = editor.permitted && sheet.editable;
  const copyLabel = label("另存副本…", "Save a copy…");
  const saveLabel = source.saveOriginal ? label("保存", "Save") : copyLabel;
  const copy = () => { void editor.save({ copy: true }).catch(() => {}); };
  const save = () => { void editor.save().catch(() => {}); };
  const groupDisabled = !permitted || editor.busy || pending;
  const anchor = selection ?? cursor;
  const start = { row: Math.min(anchor.row, cursor.row), column: Math.min(anchor.column, cursor.column) };
  const end = { row: Math.max(anchor.row, cursor.row), column: Math.max(anchor.column, cursor.column) };
  const styleTarget = { sheetId: sheet.sheetId, start, end, revision: editor.revision };
  const cellStyle = workbookSelectionStyle(visible?.window.cells ?? [], styleTarget, session.defaultStyle);
  const formatUnavailable = !permitted ? label("此工作表只读。", "This worksheet is read only.")
    : groupDisabled || editor.saving ? label("工作簿正忙，请稍候。", "Wait for the workbook to finish updating.") : undefined;
  const sameStyleTarget = styleRequest && styleRequest.target.sheetId === styleTarget.sheetId
    && styleRequest.target.revision === styleTarget.revision
    && ["start", "end"].every((endpoint) => styleRequest.target[endpoint].row === styleTarget[endpoint].row
      && styleRequest.target[endpoint].column === styleTarget[endpoint].column);
  const activeStyleRequest = active && !formatUnavailable && sameStyleTarget ? styleRequest : null;
  const closeStyleMenu = React.useCallback((returnFocus) => {
    setStyleRequest(null);
    if (returnFocus && styleRequest?.opener.isConnected) styleRequest.opener.focus({ preventScroll: true });
  }, [styleRequest]);

  function applyStyle(target, field, value) {
    return editor.style(target, field, field === "border" ? { preset: value, ...borderLine } : value);
  }

  async function chooseStyle({ target, field }, value) {
    if (await applyStyle(target, field, value)) setStyleActions((previous) => ({ ...previous, [field]: value }));
  }

  function styleButtons(field) {
    const menuId = id + "-" + field;
    return <WorkbookStyleButtons label={label} field={field} state={cellStyle[field]} lastValue={styleActions[field]}
      menuId={menuId} unavailable={formatUnavailable} expanded={activeStyleRequest?.field === field}
      apply={(value) => applyStyle(styleTarget, field, value)} toggle={(opener) => {
        setStyleRequest(activeStyleRequest?.field === field ? null : { field, menuId, target: styleTarget, opener });
      }} />;
  }
  const frozen = !!visible?.window.frozenRows && !!visible?.window.frozenCols;
  const autoFilter = visible?.window.autoFilter;
  const pivot = visible?.window.pivots?.find(({ bounds }) => includesWorkbookPoint(bounds, cursor));
  const filterLabel = label("自动筛选", "AutoFilter");
  const filterUnavailable = label("此区域的自动筛选为只读。", "AutoFilter is read only for this range.");
  const findLabel = label("查找", "Find");
  const replaceLabel = label("替换", "Replace");
  const findChord = source.platform === "macos" ? "⌘F" : "Ctrl+F";
  const replaceChord = source.platform === "macos" ? "⇧⌘H" : "Ctrl+H";
  const groups = [
    { id: "home", label: label("开始", "Home"), groups: [{
      label: label("字体", "Font"),
      content: <WorkbookFontControls label={label} platform={source.platform} state={cellStyle}
        unavailable={formatUnavailable} apply={(field, value) => editor.style(styleTarget, field, value)}>
        {styleButtons("border")}{styleButtons("fillColor")}{styleButtons("textColor")}
      </WorkbookFontControls>,
    }, {
      label: label("对齐方式", "Alignment"),
      content: <WorkbookAlignment label={label} state={cellStyle}
        unavailable={formatUnavailable} apply={(field, value) => editor.style(styleTarget, field, value)}
        merged={selectionMerged(visible?.window.merges, start, end)}
        onMerge={() => { clearCutState(); void editor.mergeCells(sheet.sheetId, start, end); }} />,
    }, {
      label: label("数字", "Number"),
      content: <div className="taoffice-excel-ribbon-stack">
        <Button disabled={groupDisabled} data-testid="taoffice-excel-currency"
          onClick={() => void editor.format(sheet.sheetId, start, end, "currency")}>{label("货币格式", "Currency format")}</Button>
        <Button disabled={groupDisabled} data-testid="taoffice-excel-percent"
          onClick={() => void editor.format(sheet.sheetId, start, end, "percent")}>{label("百分比格式", "Percent format")}</Button>
        <WorkbookDecimalButtons label={label} unavailable={formatUnavailable}
          onChange={(format) => void editor.format(sheet.sheetId, start, end, format)} />
      </div>,
    }, {
      label: label("单元格", "Cells"),
      content: <form className="taoffice-excel-dimensions taoffice-excel-ribbon-stack" onSubmit={(event) => {
        event.preventDefault();
        void editor.resize(sheet.sheetId, start.column, end.column, Number(columnWidth));
      }}>
        <label>{label("列宽", "Column width")}
          <input className="taomni-input" type="number" min={3} max={60} step={0.25}
            data-testid="taoffice-excel-column-width" disabled={groupDisabled}
            value={columnWidth} onChange={(event) => setColumnWidth(event.target.value)} />
        </label>
        <Button type="submit" disabled={groupDisabled || !columnWidth}
          data-testid="taoffice-excel-apply-width">{label("应用列宽", "Apply column width")}</Button>
      </form>,
    }, {
      label: label("编辑", "Editing"), content: <div className="taoffice-excel-ribbon-stack">
        <Button disabled={groupDisabled || editor.saving} data-testid="taoffice-excel-clear-selection"
          onClick={() => {
            clearCutState();
            if (anchor.bandKind) void editor.clearBand(sheet.sheetId, anchor.bandKind, start[anchor.bandKind], end[anchor.bandKind]);
            else void editor.clear(sheet.sheetId, start, end);
          }}>{label("清空选区", "Clear selection")}</Button>
        <div className="taoffice-excel-ribbon-row">
          <IconButton className="taoffice-ribbon-icon" data-testid="taoffice-excel-find" label={findLabel} hint={findLabel + " (" + findChord + ")"}
            onClick={(event) => setFind({ opener: event.currentTarget })}><Search size={15} aria-hidden="true" /></IconButton>
          <IconButton className="taoffice-ribbon-icon" data-testid="taoffice-excel-replace" label={replaceLabel}
            hint={replaceLabel + " (" + replaceChord + ")"}
            disabled={!permitted} onClick={(event) => setFind({ opener: event.currentTarget })}>
            <Replace size={15} aria-hidden="true" />
          </IconButton>
        </div>
      </div>,
    }, ...((source.openRecovery || source.openDrafts) ? [{
      label: label("恢复", "Recovery"),
      content: <div className="taoffice-excel-ribbon-stack">
        {source.openRecovery && <Button data-testid="taoffice-document-open-backups" disabled={editor.saving}
          onClick={source.openRecovery}>{label("恢复上一版本…", "Restore previous version…")}</Button>}
        {source.openDrafts && <Button data-testid="taoffice-document-open-drafts" disabled={editor.saving}
          onClick={source.openDrafts}>{label("恢复草稿…", "Recover draft…")}</Button>}
      </div>,
    }] : [])] },
    { id: "insert", label: label("插入", "Insert"), groups: [{
      label: label("表格", "Tables"),
      content: <><Button disabled={!permitted || start.row === end.row} aria-disabled={groupDisabled || editor.saving || undefined}
        aria-haspopup="dialog" data-testid="taoffice-excel-create-table" onClick={(event) => {
          if (groupDisabled || editor.saving) return;
          setTableResult(null);
          setTableRequest({ sheetId: sheet.sheetId, start, end, revision: editor.revision, opener: event.currentTarget });
        }}><Table2 size={15} aria-hidden="true" />{label("表格…", "Table…")}</Button>
        <Button disabled={!permitted} aria-disabled={groupDisabled || editor.saving || undefined}
          aria-haspopup="dialog" data-testid="taoffice-excel-create-pivot" onClick={(event) => {
            if (groupDisabled || editor.saving) return;
            setPivotResult(null);
            setPivotRequest({ sheetId: sheet.sheetId, start, end, revision: editor.revision, opener: event.currentTarget });
          }}><TableProperties size={15} aria-hidden="true" />{label("透视表…", "PivotTable…")}</Button></>,
    }, {
      label: label("图表", "Charts"),
      content: <Button disabled={groupDisabled || editor.saving} data-testid="taoffice-excel-insert-column-chart"
        onClick={() => void editor.insertColumnChart(sheet.sheetId, start, end)}>
        <ChartColumn size={15} aria-hidden="true" />{label("柱形图", "Column chart")}
      </Button>,
    }] },
    { id: "data", label: label("数据", "Data"), groups: [{
      label: label("排序和筛选", "Sort and Filter"),
      content: <><Button disabled={!permitted} aria-disabled={editor.busy || pending || editor.saving || undefined}
        data-testid="taoffice-excel-sort" aria-haspopup="dialog" aria-expanded={!!sortRequest}
        aria-controls={sortRequest?.panelId} onClick={(event) => {
          if (groupDisabled || editor.saving) return;
          if (sortRequest) closeSort(false);
          else {
            closeFilter(false);
            setSortRequest({ opener: event.currentTarget, panelId: id + "-sort",
              command: { sheetId: sheet.sheetId, start, end, cursor, revision: editor.revision } });
          }
        }}><ArrowDownUp size={15} aria-hidden="true" />{label("排序", "Sort")}</Button>
        <Button disabled={groupDisabled || editor.saving || !autoFilter?.editable}
        data-testid="taoffice-excel-auto-filter" aria-pressed={!!autoFilter?.range}
        onClick={() => void editor.toggleFilter(sheet.sheetId, start, end)}>
        <ListFilter size={15} aria-hidden="true" />{filterLabel}
        </Button></>,
    }, {
      label: label("透视表", "PivotTable"),
      content: <Button disabled={!permitted || !pivot?.source} aria-disabled={groupDisabled || editor.saving || undefined}
        aria-description={!pivot ? label("选择透视表内的单元格。", "Select a cell in a PivotTable.") : undefined}
        data-testid="taoffice-excel-refresh-pivot" onClick={async () => {
          if (groupDisabled || editor.saving || !pivot?.source) return;
          const result = await editor.refreshPivot(sheet.sheetId, pivot.path);
          if (result) setPivotResult({ name: result.name, revision: result.state.revision, refreshed: true });
        }}><RefreshCw size={15} aria-hidden="true" />{label("刷新透视表", "Refresh PivotTable")}</Button>,
    }] },
    { id: "view", label: label("视图", "View"), groups: [{
      label: label("窗口", "Window"),
      content: <Button disabled={groupDisabled} data-testid="taoffice-excel-freeze"
        aria-pressed={frozen} onClick={() => void editor.freeze(sheet.sheetId, !frozen)}>
        {frozen ? label("取消冻结", "Unfreeze panes") : label("冻结首行和首列", "Freeze first row and column")}
      </Button>,
    }],
    },
  ];

  function captureSelection(sheetId, text, cells, first, last, isCut) {
    const firstRow = Math.min(first.row, last.row);
    const firstCol = Math.min(first.column, last.column);
    const rows = Math.abs(first.row - last.row) + 1;
    const columns = Math.abs(first.column - last.column) + 1;
    const inputs = Array.from({ length: rows }, (_, vertical) => Array.from({ length: columns }, (_, horizontal) => {
      const cell = cells.get(cellKey(firstRow + vertical, firstCol + horizontal));
      return { value: cell?.typedValue ?? { kind: "empty" }, formula: cell?.formula };
    }));
    const clipId = crypto.getRandomValues(new Uint32Array(4)).join("-");
    const cut = isCut ? {
      sheetId,
      start: { row: firstRow, column: firstCol },
      end: { row: firstRow + rows - 1, column: firstCol + columns - 1 },
    } : null;
    const entry = { id: clipId, text, origin: { row: firstRow, column: firstCol }, inputs, cut, synced: false };
    clipboard.current = entry;
    setCutRange(cut);
    return entry;
  }

  function clearCutState() {
    setCutRange(null);
    if (clipboard.current?.cut) clipboard.current = { ...clipboard.current, cut: null };
  }

  async function pasteSelectionEntry(sheetId, target, copy) {
    const applied = await editor.pasteSelection(sheetId, target, copy);
    if (applied && copy.cut) clearCutState();
    return applied;
  }

  async function pasteFromMenu(sheetId, target) {
    const copy = clipboard.current;
    if (copy && !copy.synced) return pasteSelectionEntry(sheetId, target, copy);
    let text = "";
    try {
      if (navigator.clipboard?.readText) text = await navigator.clipboard.readText();
    } catch {
      text = "";
    }
    if (copy && (!text || copy.text === text)) return pasteSelectionEntry(sheetId, target, copy);
    if (text) {
      clearCutState();
      return editor.apply(sheetId, target, fromTsv(text));
    }
    return false;
  }

  const gridEditor = {
    ...editor, permitted, edits: EMPTY_EDITS, formulaBar: true, cutRange, cancelCut: clearCutState,
    onSelect: (first) => { setSelection(first); setStyleRequest(null); },
    filter: {
      request: filterRequest, disabled: !permitted || editor.busy || editor.saving || pending,
      reason: permitted ? filterUnavailable : label("此工作表只读。", "This worksheet is read only."),
      open: (column, opener, tableKey) => {
        if (opener === filterRequest?.opener) closeFilter(false);
        else setFilterRequest({ sheetId: sheet.sheetId, column, opener, tableKey,
          revision: editor.revision, panelId: id + "-column-filter" });
      },
    },
    apply: (sheetId, _address, _original, input, point) => {
      clearCutState();
      return editor.apply(sheetId, point, [[input]]);
    },
    clear: (sheetId, first, last) => {
      clearCutState();
      return editor.clear(sheetId, first, last);
    },
    copy: (event, text, cells, first, last) => {
      event.preventDefault();
      const entry = captureSelection(sheet.sheetId, text, cells, first, last, false);
      entry.synced = true;
      event.clipboardData.setData("text/plain", text);
      event.clipboardData.setData("application/x-taomni-workbook-selection", entry.id);
    },
    cut: (event, text, cells, first, last) => {
      if (groupDisabled || editor.saving) return;
      event.preventDefault();
      const entry = captureSelection(sheet.sheetId, text, cells, first, last, true);
      entry.synced = true;
      event.clipboardData.setData("text/plain", text);
      event.clipboardData.setData("application/x-taomni-workbook-selection", entry.id);
    },
    paste: (sheetId, start, event) => {
      const text = event.clipboardData.getData("text/plain");
      const clipId = event.clipboardData.getData("application/x-taomni-workbook-selection");
      const copy = clipboard.current;
      if (clipId && copy?.id === clipId && copy.text === text) {
        void pasteSelectionEntry(sheetId, start, copy);
        return;
      }
      if (text) {
        clearCutState();
        void editor.apply(sheetId, start, fromTsv(text));
      }
    },
    contextMenu: {
      canEdit: !groupDisabled && !editor.saving,
      canFilter: !groupDisabled && !editor.saving && Boolean(autoFilter?.editable),
      filtered: Boolean(autoFilter?.range),
      copy: (text, cells, first, last) => {
        const entry = captureSelection(sheet.sheetId, text, cells, first, last, false);
        void navigator.clipboard?.writeText?.(text)?.then(() => { entry.synced = true; }, () => {});
      },
      cut: (text, cells, first, last) => {
        if (groupDisabled || editor.saving) return;
        const entry = captureSelection(sheet.sheetId, text, cells, first, last, true);
        void navigator.clipboard?.writeText?.(text)?.then(() => { entry.synced = true; }, () => {});
      },
      paste: (sheetId, target) => pasteFromMenu(sheetId, target),
      toggleFilter: () => void editor.toggleFilter(sheet.sheetId, start, end),
      openSort: (opener) => {
        if (groupDisabled || editor.saving) return;
        closeFilter(false);
        setSortRequest({ opener, panelId: id + "-sort",
          command: { sheetId: sheet.sheetId, start, end, cursor, revision: editor.revision } });
      },
    },
    headerMenu: {
      canEdit: !groupDisabled && !editor.saving,
      clear: (kind, first, last) => { clearCutState(); return editor.clearBand(sheet.sheetId, kind, first, last); },
      mutate: (op, at, count) => { clearCutState(); void editor.mutateRowsOrColumns(sheet.sheetId, op, at, count); },
      hideRows: (rows, hidden) => { void editor.setRowsHidden(sheet.sheetId, rows, hidden); },
      hideColumns: (columns, hidden) => { void editor.setColumnsHidden(sheet.sheetId, columns, hidden); },
      openSize: (kind, first, last, initial, opener) => {
        if (groupDisabled || editor.saving) return;
        setDimensionRequest({
          kind, sheetId: sheet.sheetId, first, last, opener,
          initial: kind === "row" ? (initial ?? 15) : Number(columnWidth) || 12,
        });
      },
    },
  };

  async function insertWorksheet(index, opener) {
    clearCutState();
    if (!await editor.mutateSheet({ action: "add", index })) return;
    sheetNavigation.current?.switchSheet();
    setReferenceViewport(null);
    setCursor(ORIGIN);
    setSelection(null);
    setSheetIndex(index);
    if (opener) focusNewSheet.current = { index, opener };
  }

  React.useLayoutEffect(() => {
    const request = focusNewSheet.current;
    if (!request) return;
    if (active && pending) return;
    focusNewSheet.current = null;
    if (active && activeSheetIndex === request.index
      && (document.activeElement === request.opener || document.activeElement === document.body)) {
      document.getElementById(`${id}-worksheet`)?.querySelector('[role="gridcell"][data-address="A1"]')?.focus();
    }
  }, [active, activeSheetIndex, pending, id]);

  function openSheetMenu(event, index, pointer) {
    if (!active || !worksheetTabMenuAvailable() || editor.saving) return;
    event.preventDefault();
    event.stopPropagation();
    const target = event.currentTarget;
    target.focus({ preventScroll: true });
    chooseSheet(index);
    setSheetMenu({
      index,
      count: sheets.length,
      editable: sheets[index]?.editable,
      trigger: target,
      point: pointer && (event.clientX || event.clientY) ? { x: event.clientX, y: event.clientY } : null,
    });
  }
  return <div className="taoffice-excel taoffice-excel-enhanced" data-testid="taoffice-excel"
    onKeyDown={(event) => {
      if (!active || event.defaultPrevented || event.nativeEvent.isComposing || event.keyCode === 229) return;
      const modifier = source.platform === "macos" ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
      if (modifier && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "s" && editor.dirty) {
        event.preventDefault();
        event.stopPropagation();
        save();
        return;
      }
      if (!find && modifier && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "f") {
        event.preventDefault();
        event.stopPropagation();
        setFind({ opener: document.activeElement });
        return;
      }
      if (event.target.closest("input, textarea, select")) return;
      const key = event.key.toLowerCase();
      // Preserve macOS Cmd+H (Hide application); use Shift+Cmd+H on macOS and Ctrl+H elsewhere.
      const replaceModifier = source.platform === "macos" ? event.metaKey && !event.ctrlKey && event.shiftKey : event.ctrlKey && !event.metaKey && !event.shiftKey;
      if (!find && permitted && replaceModifier && !event.altKey && key === "h") {
        event.preventDefault();
        event.stopPropagation();
        setFind({ opener: document.activeElement });
        return;
      }
      const field = fontShortcuts.get(key);
      if (!formatUnavailable && modifier && !event.altKey && !event.shiftKey && field
        && (field !== "underline" || event.target.closest('[role="gridcell"]'))) {
        event.preventDefault();
        event.stopPropagation();
        if (!event.repeat) void editor.style(styleTarget, field, !cellStyle[field].value);
        return;
      }
      documentHistoryShortcut(event, source.platform, editor);
    }}>
    <DocumentRibbon name={source.name} platform={source.platform} label={label}
      draft={editor} canSave={editor.dirty && !editor.busy} onSave={save} saveLabel={saveLabel}
      saveTestId={editor.permitted ? source.saveOriginal ? "taoffice-document-save" : "taoffice-excel-save-copy" : undefined}
      copy={editor.permitted && source.saveOriginal && <Button data-testid="taoffice-excel-save-copy"
        disabled={!editor.dirty || editor.busy || editor.saving} onClick={copy}>{copyLabel}</Button>}
      menuGroups={[{ label: label("格式", "Format"), children: [
        { label: selectionMerged(visible?.window.merges, start, end) ? label("取消合并单元格", "Unmerge cells") : label("合并单元格", "Merge cells"),
          disabled: !!formatUnavailable, onClick: () => { clearCutState(); void editor.mergeCells(sheet.sheetId, start, end); } },
        { label: label("增加小数位数", "Increase decimal places"), disabled: !!formatUnavailable,
          onClick: () => void editor.format(sheet.sheetId, start, end, "increaseDecimal") },
        { label: label("减少小数位数", "Decrease decimal places"), disabled: !!formatUnavailable,
          onClick: () => void editor.format(sheet.sheetId, start, end, "decreaseDecimal") },
      ] }, { label: label("视图", "View"), children: [
        { label: label("冻结首行和首列", "Freeze first row and column"), checked: frozen, disabled: groupDisabled,
          onClick: () => void editor.freeze(sheet.sheetId, !frozen) },
      ] }]}
      groupsByTab={groups} testId="taoffice-excel-ribbon" />
    {!permitted && <p className="taoffice-excel-feedback" role="status" data-testid="taoffice-excel-readonly">
      {label("此工作表只读。", "This worksheet is read only.")}
    </p>}
    {permitted && autoFilter && !autoFilter.editable && <p className="taoffice-excel-feedback" role="status">
      {filterUnavailable}
    </p>}
    {projectionError && <p role="alert" className="taoffice-excel-feedback">{projectionError}</p>}
    {!range && !projectionError && <p role="status" className="taoffice-excel-feedback">{label("正在读取工作表…", "Reading worksheet…")}</p>}
    <section id={`${id}-worksheet`} aria-labelledby={`${id}-sheet-${activeSheetIndex}`}
      role="tabpanel" className="taoffice-excel-panel">
      {(visible || range) && <Worksheet range={visible ?? range} cursor={cursor} move={setCursor}
        active={active} pending={pending} label={label} platform={source.platform} editor={gridEditor}
        located={located} sheetId={sheet.sheetId} sheetName={sheet.name}
        loadingSheet={!visible} sheetNavigation={sheetNavigation} projectionFailed={Boolean(projectionError)}
        referenceViewport={referenceViewport} setReferenceViewport={setReferenceViewport}
        onBrowseSheet={(delta) => chooseSheet(activeSheetIndex + delta)}
        onReturnToSheet={(sheetId, point) => chooseSheet(sheets.findIndex((entry) => entry.sheetId === sheetId), point)} />}
    </section>
    <div className="taoffice-excel-sheets">
      <SectionTabs className="taoffice-excel-sheet-list" aria-label={label("工作表", "Worksheets")}>
        {sheets.map((entry, index) => <React.Fragment key={entry.sheetId}><button id={`${id}-sheet-${index}`}
          type="button" className="taomni-section-tab" {...sectionTab(activeSheetIndex === index)}
          aria-controls={`${id}-worksheet`} data-testid="taoffice-excel-sheet" data-sheet-name={entry.name}
          onPointerDown={(event) => { if (index !== activeSheetIndex && sheetNavigation.current?.beforeSwitch()) event.preventDefault(); }}
          onContextMenu={(event) => openSheetMenu(event, index, true)}
          onKeyDown={(event) => {
            if (!event.defaultPrevented && !event.nativeEvent.isComposing && event.keyCode !== 229
              && !event.ctrlKey && !event.metaKey && !event.altKey
              && (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10"))) {
              openSheetMenu(event, index, false);
            }
          }}
          hidden={inlineName === entry.sheetId} onDoubleClick={() => {
            if (active && editor.permitted && !editor.busy && !editor.saving && entry.editable) {
              setInlineName(entry.sheetId);
            }
          }}
          onClick={() => chooseSheet(index)}>{entry.name}</button>
          {active && inlineName === entry.sheetId && <WorksheetTabName name={entry.name} label={label}
            rename={(name) => editor.mutateSheet({ action: "rename", index, name }, true)}
            close={(restore) => {
              setInlineName(null);
              if (restore) requestAnimationFrame(() => {
                const tab = document.getElementById(`${id}-sheet-${index}`);
                if (document.activeElement === document.body && tab?.getAttribute("aria-selected") === "true") {
                  tab.focus({ preventScroll: true });
                }
              });
            }} />}
        </React.Fragment>)}
      </SectionTabs>
      <IconButton className="taoffice-ribbon-icon taoffice-excel-sheet-add" data-testid="taoffice-excel-sheet-add"
        label={label("新建工作表", "New worksheet")} disabled={!active || !editor.permitted || editor.busy || editor.saving || pending || pointing || !!inlineName}
        onClick={(event) => { void insertWorksheet(sheets.length, event.currentTarget); }}>
        <Plus size={16} aria-hidden="true" />
      </IconButton>
    </div>
    {active && sheetMenu && <WorksheetTabMenu request={sheetMenu} close={() => setSheetMenu(null)} label={label}
      commands={{
        canEdit: editor.permitted && !editor.busy && !editor.saving && !pending,
        insert: (index) => { void insertWorksheet(index); },
        openRename: (index, opener) => {
          setRenameRequest({ index, currentName: sheets[index]?.name ?? "", opener });
        },
        remove: async (index) => {
          clearCutState();
          if (await editor.mutateSheet({ action: "remove", index })) {
            setSheetIndex((current) => Math.max(0, Math.min(current, sheets.length - 2)));
          }
        },
        move: async (from, to) => {
          clearCutState();
          if (await editor.mutateSheet({ action: "move", index: from, to })) setSheetIndex(to);
        },
      }} />}
    {active && dimensionRequest && <WorksheetDimensionDialog request={dimensionRequest} label={label}
      onApply={(value) => dimensionRequest.kind === "row"
        ? editor.setRowHeight(dimensionRequest.sheetId, dimensionRequest.first, dimensionRequest.last, value)
        : editor.resize(dimensionRequest.sheetId, dimensionRequest.first, dimensionRequest.last, value).then((ok) => {
          if (ok) setColumnWidth(String(value));
          return ok;
        })}
      onClose={() => setDimensionRequest(null)} />}
    {active && renameRequest && <WorksheetRenameDialog request={renameRequest} label={label}
      onApply={(name) => editor.mutateSheet({ action: "rename", index: renameRequest.index, name }, true)}
      onClose={() => setRenameRequest(null)} />}
    {activeStyleRequest && <WorkbookStyleMenu key={activeStyleRequest.field} label={label} request={activeStyleRequest}
      state={cellStyle[activeStyleRequest.field]} choose={chooseStyle} close={closeStyleMenu} borderLine={borderLine}
      changeBorderLine={(patch) => setBorderLine((previous) => ({ ...previous, ...patch }))} />}
    {showConflict && <DocumentSaveConflict label={label} source={source} draft={editor} />}
    {active && filterRequest && <WorkbookColumnFilter key={(filterRequest.tableKey ?? "") + ":" + filterRequest.column}
      request={filterRequest} label={label} onClose={closeFilter} onLoad={editor.filterValues}
      onApply={editor.applyColumnFilter} />}
    {active && sortRequest && <WorkbookSortPopover request={sortRequest} label={label}
      onLoad={editor.sortOptions} onApply={editor.sortRows} onClose={closeSort} />}
    {active && tableRequest && <WorkbookTableDialog request={tableRequest} label={label} onApply={editor.createTable}
      onClose={(name) => {
        if (name) setTableResult({ name, revision: tableRequest.revision + 1 });
        setTableRequest(null);
      }} />}
    {tableResult?.revision === editor.revision && <p role="status" className="taoffice-excel-feedback" data-testid="taoffice-excel-table-created">
      {label(`已创建表格 ${tableResult.name}。`, `Created table ${tableResult.name}.`)}
    </p>}
    {active && pivotRequest && <WorkbookPivotDialog request={pivotRequest} label={label} onLoad={editor.pivotOptions}
      onApply={editor.createPivot} onClose={(name) => {
        if (name) setPivotResult({ name, revision: pivotRequest.revision + 1, refreshed: false });
        setPivotRequest(null);
      }} />}
    {pivotResult?.revision === editor.revision && <p role="status" className="taoffice-excel-feedback" data-testid="taoffice-excel-pivot-status">
      {pivotResult.refreshed ? label(`已刷新 ${pivotResult.name}。`, `Refreshed ${pivotResult.name}.`)
        : label(`已创建 ${pivotResult.name}。`, `Created ${pivotResult.name}.`)}
    </p>}
    {find && <WorkbookFindDialog editor={editor} sheetId={sheet.sheetId} label={label} returnFocus={find.opener}
      onClose={() => setFind(null)} editable={permitted} cursor={cursor} onLocate={(point) => {
        setSelection(null);
        setCursor(point);
        setLocated(point);
      }} />}
    {editor.error && !showConflict && <p role="alert" className="taoffice-excel-feedback" data-testid="taoffice-excel-copy-error">{editor.error}</p>}
    {editor.draftError && <p role="status" className="taoffice-excel-feedback">
      {label("当前草稿尚未落盘。", "The current draft has not been stored.")} {editor.draftError}
    </p>}
    {editor.output && <p role="status" className="taoffice-excel-feedback" data-testid="taoffice-excel-copy-output">
      {label("已保存副本", "Saved copy")} {editor.output}
    </p>}
    {active && visible && !pending && <WorkbookSelectionStatus session={session} sheetId={sheet.sheetId}
      revision={editor.revision} cells={visible.window.cells} kind={anchor.bandKind} start={start} end={end} label={label} />}
    {editor.revision > 0 && <p role="status" className="taoffice-excel-feedback" data-testid="taoffice-excel-calculation">
      {pending ? label("正在计算公式…", "Calculating formulas…") : visible?.window.recalculated
        ? label("公式已重算。", "Formulas recalculated.")
        : label("部分公式保留了缓存结果。", "Some formulas retain cached results.")}
    </p>}
  </div>;
}
