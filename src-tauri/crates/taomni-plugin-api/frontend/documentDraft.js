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

  function save({ allowUnedited = false } = {}) {
    if (task.current) return task.current;
    const snapshot = history.snapshot();
    const session = scope.current;
    if (!session || !source.saveCopy || (!allowUnedited && !history.dirty)) return Promise.resolve(false);
    setSaving(true);
    setError("");

    const work = Promise.resolve().then(async () => {
      const bytes = await createCopy(snapshot.value);
      if (scope.current !== session) return false;
      const path = await source.saveCopy(bytes);
      if (scope.current !== session || !path) return false;
      history.acknowledge(snapshot);
      setOutput(path);
      return !history.dirty;
    }).catch((failure) => {
      if (scope.current === session) setError(String(failure));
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
      save: () => latest.current.save(),
      discard: () => latest.current.discard(),
    });
  }, [dirty, source]);

  return {
    edits, revision, dirty, saving, error, output, edit, save,
    canUndo: history.canUndo, canRedo: history.canRedo,
    undo: () => moveHistory("undo"), redo: () => moveHistory("redo"),
  };
}
