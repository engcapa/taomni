const { React } = globalThis.__taomniHost;
const MAX_RANGE = 4096;

export function useWorkbookSession(session, source) {
  const [state, setState] = React.useState(session);
  const [saved, setSaved] = React.useState(session.identity);
  const [busy, setBusy] = React.useState(false);
  const [saving, setSaving] = React.useState(false);
  const [error, setError] = React.useState("");
  const [output, setOutput] = React.useState("");
  const current = React.useRef(state);
  const operation = React.useRef(null);
  const savingTask = React.useRef(null);
  const mounted = React.useRef(false);
  const saveOpener = React.useRef(null);
  const last = React.useRef(null);
  const attempt = React.useRef(null);
  const permitted = !source.readOnly && !session.readOnly && !!source.saveCopy;
  const dirty = state.identity !== saved;

  React.useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  function applyOperation(name, parameters) {
    if (!permitted || operation.current) return Promise.resolve(false);
    setBusy(true);
    setError("");
    const task = session.call(name, { ...parameters, revision: current.current.revision })
      .then((updated) => {
        if (!mounted.current) return false;
        const state = updated.state ?? updated;
        current.current = state;
        setState(state);
        setOutput("");
        return updated.state ? updated : true;
      }).catch((failure) => {
        if (mounted.current) setError(failure.message);
        return false;
      }).finally(() => {
        if (operation.current === task) operation.current = null;
        if (mounted.current) setBusy(false);
      });
    operation.current = task;
    return task;
  }

  function apply(sheetId, start, inputs) {
    return applyOperation("apply", { sheetId, start, inputs });
  }

  function clear(sheetId, first, last) {
    const start = { row: Math.min(first.row, last.row), column: Math.min(first.column, last.column) };
    const rows = Math.abs(first.row - last.row) + 1;
    const columns = Math.abs(first.column - last.column) + 1;
    if (rows * columns > MAX_RANGE) {
      setError("The range exceeds the workbook editing limit.");
      return Promise.resolve(false);
    }
    return apply(sheetId, start, Array.from({ length: rows }, () => Array(columns).fill("")));
  }

  function save({ copy = false, keepError = false } = {}) {
    if (savingTask.current) return savingTask.current;
    const snapshot = current.current;
    if (!permitted || snapshot.identity === last.current?.saved || operation.current) return Promise.resolve(false);
    const original = !copy && source.saveOriginal;
    if (original) saveOpener.current = document.activeElement;
    setSaving(true);
    if (!keepError) setError("");
    const task = session.call("save", { revision: snapshot.revision }).then(async (buffer) => {
      if (!mounted.current) return false;
      const bytes = new Uint8Array(buffer);
      if (original) {
        if (attempt.current?.revision !== snapshot.revision) {
          attempt.current = { revision: snapshot.revision, requestId: crypto.randomUUID() };
        }
        const request = attempt.current;
        const receipt = await original({ ...request, bytes });
        if (!mounted.current) return false;
        if (receipt.revision !== request.revision || receipt.requestId !== request.requestId) {
          throw new Error("uncertain: Invalid save confirmation");
        }
        attempt.current = null;
        setSaved(snapshot.identity);
      } else {
        const path = await source.saveCopy(bytes);
        if (!mounted.current || !path) return false;
        setOutput(path);
        if (!source.saveOriginal) setSaved(snapshot.identity);
      }
      return (copy && !!source.saveOriginal) || snapshot.identity === current.current.identity;
    }).catch((failure) => {
      if (mounted.current && !keepError) setError(failure?.message ?? String(failure));
      throw failure;
    }).finally(() => {
      if (savingTask.current === task) savingTask.current = null;
      if (mounted.current) setSaving(false);
    });
    savingTask.current = task;
    return task;
  }

  React.useLayoutEffect(() => { last.current = { save, saved }; });
  React.useLayoutEffect(() => {
    if (dirty && source.trackDraft) {
      return source.trackDraft({
        save: () => last.current.save(),
        discard: () => session.close(),
        saveMode: source.saveOriginal ? "original" : "copy",
      });
    }
  }, [dirty, session, source]);

  return {
    revision: state.revision, canUndo: state.canUndo && !busy, canRedo: state.canRedo && !busy,
    busy, saving, dirty, error, output, permitted, apply, clear, save, saveFocus: saveOpener.current,
    pasteSelection: (sheetId, start, copy) => applyOperation("pasteSelection", { sheetId, start, copy }),
    findNext: (sheetId, query, cursor) =>
      session.call("findNext", { sheetId, query, cursor, revision: current.current.revision }),
    replaceText: (sheetId, query, replacement) =>
      applyOperation("replaceText", { sheetId, query, replacement }),
    format: (sheetId, start, end, format) => applyOperation("format", { sheetId, start, end, format }),
    freeze: (sheetId, frozen) => applyOperation("freeze", { sheetId, frozen }),
    resize: (sheetId, first, last, width) => applyOperation("resize", { sheetId, first, last, width }),
    toggleFilter: (sheetId, start, end) => applyOperation("toggleFilter", { sheetId, start, end }),
    filterValues: ({ sheetId, column, tableKey, revision }) =>
      session.call("filterValues", { sheetId, column, tableKey, revision }),
    applyColumnFilter: ({ sheetId, column, tableKey, revision }, selected) => revision === current.current.revision
      ? applyOperation("applyColumnFilter", { sheetId, column, tableKey, selected }) : Promise.resolve(false),
    undo: () => void applyOperation("history", { direction: "undo" }),
    redo: () => void applyOperation("history", { direction: "redo" }),
    clearError: () => setError(""),
  };
}
