import { createDocumentHistory } from "./documentHistory.js";

const { useLayoutEffect, useRef, useState } = globalThis.__taomniHost.React;

function sameEdits(first, second) {
  return first.size === second.size && [...first].every(([id, text]) => second.get(id) === text);
}

export function useDocumentDraft(source, createCopy, { concurrentEdits = false } = {}) {
  const [history] = useState(() => createDocumentHistory(sameEdits, new Map()));
  const [, refresh] = useState(0);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [output, setOutput] = useState("");
  const task = useRef(null);
  const latest = useRef(null);
  const scope = useRef(null);
  const attempted = useRef(null);
  const saveFocus = useRef(null);
  const { value: edits, revision } = history.snapshot();
  const dirty = history.dirty;

  function onMutation() {
    refresh((value) => value + 1);
    setError("");
    setOutput("");
  }

  function edit(id, value, original) {
    if (task.current && !concurrentEdits) return;
    const next = new Map(history.snapshot().value);
    if (original === value) next.delete(id);
    else next.set(id, value);
    if (history.change(next)) onMutation();
  }

  function moveHistory(direction) {
    if (task.current && !concurrentEdits) return false;
    const changed = history[direction]();
    if (changed) onMutation();
    return changed;
  }

  function save({ allowUnedited = false, copy = false, keepError = false } = {}) {
    if (task.current) return task.current;
    const snapshot = history.snapshot();
    const session = scope.current;
    const original = !copy && source.saveOriginal;
    if (!session || (!original && !source.saveCopy) || (!allowUnedited && !history.dirty)) return Promise.resolve(false);
    if (original) saveFocus.current = document.activeElement;
    setSaving(true);
    if (!keepError) setError("");

    const work = Promise.resolve().then(async () => {
      const bytes = await createCopy(snapshot.value);
      if (scope.current !== session) return false;
      if (original) {
        if (attempted.current?.revision !== snapshot.revision) {
          attempted.current = { revision: snapshot.revision, requestId: crypto.randomUUID() };
        }
        const request = attempted.current;
        const receipt = await original({ ...request, bytes });
        if (scope.current !== session) return false;
        if (receipt.requestId !== request.requestId || receipt.revision !== request.revision) {
          throw new Error("uncertain: Invalid save confirmation");
        }
        attempted.current = null;
        history.acknowledge(snapshot);
        setOutput("");
        return !history.dirty;
      }
      const path = await source.saveCopy(bytes);
      if (scope.current !== session || !path) return false;
      if (!source.saveOriginal) history.acknowledge(snapshot);
      setOutput(path);
      return !!source.saveOriginal || !history.dirty;
    }).catch((failure) => {
      if (scope.current === session && !keepError) setError(failure?.message ?? String(failure));
      throw failure;
    }).finally(() => {
      if (task.current === work) task.current = null;
      if (scope.current === session) setSaving(false);
    });
    task.current = work;
    return work;
  }

  useLayoutEffect(() => {
    const session = {};
    scope.current = session;
    setSaving(false);
    return () => {
      scope.current = null;
      task.current = null;
      attempted.current = null;
    };
  }, [source]);

  useLayoutEffect(() => {
    latest.current = {
      save,
      discard() {
        history.discard();
        onMutation();
      },
    };
  });

  useLayoutEffect(() => {
    if (!dirty || !source.trackDraft) return;
    return source.trackDraft({
      saveMode: source.saveOriginal ? "original" : "copy",
      save: () => latest.current.save(),
      discard: () => latest.current.discard(),
    });
  }, [dirty, source]);

  return {
    edits, revision, dirty, saving, error, output, edit, save,
    clearError: () => setError(""), saveFocus: saveFocus.current,
    canUndo: history.canUndo, canRedo: history.canRedo,
    undo: () => moveHistory("undo"), redo: () => moveHistory("redo"),
  };
}
