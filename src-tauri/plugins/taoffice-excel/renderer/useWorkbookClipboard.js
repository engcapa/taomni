import { fromTsv } from "@betteroffice/xlsx/headless";
import { cellKey } from "./workbook.js";

const { React } = globalThis.__taomniHost;
const selectionType = "application/x-taomni-workbook-selection";

function captureCells(text, cells, first, last) {
  const origin = { row: Math.min(first.row, last.row), column: Math.min(first.column, last.column) };
  const end = { row: Math.max(first.row, last.row), column: Math.max(first.column, last.column) };
  const inputs = [];
  for (let row = origin.row; row <= end.row; row++) {
    const line = [];
    for (let column = origin.column; column <= end.column; column++) {
      const cell = cells.get(cellKey(row, column));
      line.push({ value: cell?.typedValue ?? { kind: "empty" }, formula: cell?.formula });
    }
    inputs.push(line);
  }
  return { text, inputs, origin, end };
}

export function useWorkbookClipboard(session, editor, sheetId, anchor, cursor) {
  const clipboard = React.useRef(null);
  const [cutRange, setCutRange] = React.useState(null);
  const prepared = React.useRef(null);
  const kind = anchor?.bandKind;
  const firstIndex = kind && Math.min(anchor[kind], cursor[kind]);
  const lastIndex = kind && Math.max(anchor[kind], cursor[kind]);

  React.useLayoutEffect(() => {
    if (!kind) return;
    const band = { sheetId, kind, first: firstIndex, last: lastIndex, revision: editor.revision };
    const snapshot = { band };
    prepared.current = snapshot;
    snapshot.pending = session.call("captureBand", band).then(
      (value) => { snapshot.value = value; }, (error) => { snapshot.error = error; },
    );
    return () => { prepared.current = null; };
  }, [session, sheetId, kind, firstIndex, lastIndex, editor.revision]);

  React.useEffect(() => () => { clipboard.current = null; }, [session]);

  function clearCutState() {
    setCutRange(null);
    if (clipboard.current?.cut) clipboard.current = { ...clipboard.current, cut: null };
  }

  function capture(isCut, event, text, cells, first, last, bandKind = first.bandKind) {
    event?.preventDefault();
    const snapshot = prepared.current;
    const entry = { id: crypto.randomUUID(), synced: false };
    clipboard.current = entry;
    setCutRange(null);
    const commit = (data, transfer) => {
      if (entry !== clipboard.current) return;
      const cut = isCut ? { sheetId, start: data.origin, end: data.end } : null;
      Object.assign(entry, data, { cut });
      setCutRange(cut);
      const write = (target) => {
        target.setData("text/plain", data.text);
        target.setData(selectionType, entry.id);
        entry.synced = true;
      };
      if (transfer) {
        write(transfer);
      } else {
        const onCopy = (event) => {
          event.preventDefault();
          event.stopImmediatePropagation();
          write(event.clipboardData);
        };
        // A menu activation has no ClipboardEvent. Reuse the WebView's native copy
        // event so that a later keyboard paste can identify this selection.
        document.addEventListener("copy", onCopy, true);
        try { document.execCommand?.("copy"); }
        finally { document.removeEventListener("copy", onCopy, true); }
        if (!entry.synced) void navigator.clipboard?.writeText?.(data.text)?.then(() => { entry.synced = true; }, () => {});
      }
    };
    if (!bandKind) {
      commit(captureCells(text, cells, first, last), event?.clipboardData);
      return;
    }
    if (snapshot?.band.kind !== bandKind || snapshot.band.first !== Math.min(first[bandKind], last[bandKind])
      || snapshot.band.last !== Math.max(first[bandKind], last[bandKind])) {
      clipboard.current = null;
      editor.reportError("The selection has changed. Select the worksheet header again.");
      return;
    }
    const finish = (transfer) => {
      if (entry !== clipboard.current) return;
      if (snapshot.error) {
        clipboard.current = null;
        editor.reportError(snapshot.error.message);
      } else commit(snapshot.value, transfer);
    };
    if (snapshot.value || snapshot.error) finish(event?.clipboardData);
    else entry.ready = snapshot.pending.then(() => finish(null));
  }

  async function paste(sheet, point, event) {
    const copy = clipboard.current;
    const transfer = event?.clipboardData;
    // ClipboardEvent data is available only during event dispatch.
    let text = transfer?.getData("text/plain") ?? "";
    const id = transfer?.getData(selectionType);
    if (copy?.ready) await copy.ready;
    if (copy !== clipboard.current) return false;
    if (!transfer && (!copy || copy.synced)) {
      try { text = await navigator.clipboard?.readText?.() ?? ""; } catch { /* Local copy still available. */ }
      if (copy !== clipboard.current) return false;
    }
    const local = transfer ? id && id === copy?.id && copy.text === text
      : copy && (!copy.synced || !text || copy.text === text);
    if (local) {
      const { ready, ...payload } = copy;
      const applied = await editor.pasteSelection(sheet, point, payload);
      if (applied && copy.cut && copy === clipboard.current) clearCutState();
      return applied;
    }
    if (text) {
      clearCutState();
      return editor.apply(sheet, point, fromTsv(text));
    }
    return false;
  }
  return { cutRange, clearCutState, capture, paste };
}
