import { createDocumentCheckpoint } from "../../../crates/taomni-plugin-api/frontend/documentCheckpoint.js";

const { React } = globalThis.__taomniHost;
const MAX_RANGE = 4096;

export function useWorkbookSession(session, source) {
  const [state, setState] = React.useState(session);
  const [saved, setSaved] = React.useState(session.identity);
  const [recovered, setRecovered] = React.useState(Boolean(source.recovered));
  const [busy, setBusy] = React.useState(false);
  const [saving, setSaving] = React.useState(false);
  const [error, setError] = React.useState("");
  const [output, setOutput] = React.useState("");
  const [draftError, setDraftError] = React.useState("");
  const current = React.useRef(state);
  const operation = React.useRef(null);
  const savingTask = React.useRef(null);
  const mounted = React.useRef(null);
  const saveOpener = React.useRef(null);
  const last = React.useRef(null);
  const attempt = React.useRef(null);
  const permitted = !source.readOnly && !session.readOnly && !!source.saveCopy;
  const revisionOffset = source.recovered?.revision ?? 0;
  const savedRevision = React.useRef(0);
  const dirty = recovered || state.identity !== saved;

  React.useLayoutEffect(() => {
    const checkpoint = createDocumentCheckpoint({
      lease: source.drafts, recovered: source.recovered,
      async serialize(revision) {
        return new Uint8Array(await session.call("save", { revision: revision - revisionOffset }));
      },
    });
    mounted.current = checkpoint;
    return () => {
      checkpoint.close();
      if (mounted.current === checkpoint) mounted.current = null;
    };
  }, [session, source, revisionOffset]);

  function applyOperation(name, parameters, propagateError = false) {
    const owner = mounted.current;
    if (!owner || !permitted || operation.current) return Promise.resolve(false);
    setBusy(true);
    setError("");
    const task = session.call(name, { ...parameters, revision: current.current.revision })
      .then((updated) => {
        if (mounted.current !== owner) return false;
        const state = updated.state ?? updated;
        current.current = state;
        setState(state);
        setOutput("");
        return updated.state ? updated : true;
      }).catch((failure) => {
        if (mounted.current === owner) {
          if (propagateError) throw failure;
          setError(failure.message);
        }
        return false;
      }).finally(() => {
        if (operation.current === task) operation.current = null;
        if (mounted.current === owner) setBusy(false);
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
    const owner = mounted.current;
    const snapshot = current.current;
    const revision = revisionOffset + snapshot.revision;
    if (!owner || !permitted || !last.current?.dirty || operation.current) return Promise.resolve(false);
    const original = !copy && source.saveOriginal;
    if (original) saveOpener.current = document.activeElement;
    setSaving(true);
    if (!keepError) setError("");
    const task = owner.bytes(revision).then(async (bytes) => {
      if (mounted.current !== owner) return false;
      if (original) {
        await owner.flush();
        if (mounted.current !== owner) return false;
        if (attempt.current?.revision !== revision) {
          attempt.current = { revision, requestId: crypto.randomUUID() };
        }
        const request = attempt.current;
        const receipt = await original({ ...request, bytes });
        if (mounted.current !== owner) return false;
        if (receipt.revision !== request.revision || receipt.requestId !== request.requestId) {
          throw new Error("uncertain: Invalid save confirmation");
        }
        attempt.current = null;
        owner.acknowledge(revision);
        savedRevision.current = snapshot.revision;
        setRecovered(false);
        setDraftError("");
        setSaved(snapshot.identity);
      } else {
        const path = await source.saveCopy(bytes);
        if (mounted.current !== owner || !path) return false;
        setOutput(path);
        if (!source.saveOriginal) setSaved(snapshot.identity);
      }
      return (copy && !!source.saveOriginal) || snapshot.identity === current.current.identity;
    }).catch((failure) => {
      if (mounted.current === owner && !keepError) setError(failure?.message ?? String(failure));
      throw failure;
    }).finally(() => {
      if (savingTask.current === task) savingTask.current = null;
      if (mounted.current === owner) setSaving(false);
    });
    savingTask.current = task;
    return task;
  }

  async function keep() {
    const owner = mounted.current;
    try {
      while (owner && mounted.current === owner) {
        await operation.current;
        if (mounted.current !== owner || savingTask.current) return false;
        if (!last.current?.dirty) return true;
        const snapshot = current.current;
        const continued = last.current?.recovered ? source.recovered?.operations ?? 0 : 0;
        const operations = Math.max(1, snapshot.revision - savedRevision.current + continued);
        if (!(await owner.persist(revisionOffset + snapshot.revision, operations))) return false;
        if (current.current.revision !== snapshot.revision || operation.current) continue;
        if (mounted.current === owner) setDraftError("");
        return true;
      }
    } catch (failure) {
      if (mounted.current === owner) setDraftError(failure?.message ?? String(failure));
      throw failure;
    }
    return false;
  }

  React.useLayoutEffect(() => { last.current = { save, keep, dirty, recovered }; });
  React.useLayoutEffect(() => {
    if (dirty && source.trackDraft) {
      return source.trackDraft({
        save: () => last.current.save(),
        async discard() {
          await mounted.current?.discard({ discover: true });
          session.close();
        },
        keep: source.drafts ? () => last.current.keep() : undefined,
        saveMode: source.saveOriginal ? "original" : "copy",
      });
    }
  }, [dirty, session, source]);

  React.useEffect(() => {
    const owner = mounted.current;
    if (!source.drafts || !owner || saving || !permitted) return;
    if (!dirty) {
      void owner.discard({ current: () => !last.current?.dirty && !operation.current }).catch((failure) => {
        if (mounted.current === owner) setDraftError(failure.message);
      });
      return;
    }
    if (!state.revision) return;
    const timer = setTimeout(() => { void last.current.keep().catch(() => {}); }, 400);
    return () => clearTimeout(timer);
  }, [dirty, state.revision, saving, permitted, source]);

  return {
    revision: state.revision, sheets: state.sheets ?? session.sheets, canUndo: state.canUndo && !busy, canRedo: state.canRedo && !busy,
    busy, saving, dirty, error, output, draftError, permitted, apply, clear, save, saveFocus: saveOpener.current,
    clearBand: (sheetId, kind, first, last) => applyOperation("clearBand", { sheetId, kind, first, last }),
    pasteSelection: (sheetId, start, copy) => applyOperation(copy.band ? "pasteBand" : "pasteSelection", { sheetId, start, copy }),
    findNext: (sheetId, query, cursor) =>
      session.call("findNext", { sheetId, query, cursor, revision: current.current.revision }),
    replaceText: (sheetId, query, replacement) =>
      applyOperation("replaceText", { sheetId, query, replacement }),
    format: (sheetId, start, end, format) => applyOperation("format", { sheetId, start, end, format }),
    style: ({ sheetId, start, end, revision }, field, value) => revision === current.current.revision
      ? applyOperation("style", { sheetId, start, end, field, value }) : Promise.resolve(false),
    freeze: (sheetId, frozen) => applyOperation("freeze", { sheetId, frozen }),
    mergeCells: (sheetId, start, end, mode, confirmedRevision) =>
      applyOperation("mergeCells", { sheetId, start, end, mode, confirmedRevision }),
    resize: (sheetId, first, last, width) => applyOperation("resize", { sheetId, first, last, width }),
    setRowHeight: (sheetId, first, last, height) => applyOperation("setRowHeight", { sheetId, first, last, height }),
    setRowsHidden: (sheetId, rows, hidden) => applyOperation("setRowsHidden", { sheetId, rows, hidden }),
    setColumnsHidden: (sheetId, columns, hidden) => applyOperation("setColumnsHidden", { sheetId, columns, hidden }),
    mutateRowsOrColumns: (sheetId, op, at, count = 1) => applyOperation("mutateRowsOrColumns", { sheetId, op, at, count }),
    mutateSheet: (params, propagateError = false) => applyOperation("mutateSheet", params, propagateError),
    toggleFilter: (sheetId, start, end) => applyOperation("toggleFilter", { sheetId, start, end }),
    insertColumnChart: (sheetId, start, end) => applyOperation("insertColumnChart", { sheetId, start, end }),
    createTable: ({ sheetId, start, end, revision }, name) => revision === current.current.revision
      ? applyOperation("createTable", { sheetId, start, end, name }, true) : Promise.resolve(false),
    pivotOptions: ({ sheetId, start, end, revision }) => session.call("pivotOptions", { sheetId, start, end, revision }),
    createPivot: ({ sheetId, start, end, revision }, fields) => revision === current.current.revision
      ? applyOperation("createPivot", { sheetId, start, end, ...fields }, true) : Promise.resolve(false),
    refreshPivot: (sheetId, path) => applyOperation("refreshPivot", { sheetId, path }),
    sortOptions: (request) => session.call("sortOptions", request),
    sortRows: (request, keyColumn, direction) => request.revision === current.current.revision
      ? applyOperation("sortRows", { ...request, keyColumn, direction }) : Promise.resolve(false),
    filterValues: ({ sheetId, column, tableKey, revision }) =>
      session.call("filterValues", { sheetId, column, tableKey, revision }),
    applyColumnFilter: ({ sheetId, column, tableKey, revision }, selected) => revision === current.current.revision
      ? applyOperation("applyColumnFilter", { sheetId, column, tableKey, selected }) : Promise.resolve(false),
    undo: () => void applyOperation("history", { direction: "undo" }),
    redo: () => void applyOperation("history", { direction: "redo" }),
    reportError: setError,
    clearError: () => setError(""),
  };
}
