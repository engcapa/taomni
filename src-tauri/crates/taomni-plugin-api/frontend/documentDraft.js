import { createDocumentHistory } from "./documentHistory.js";

const { useLayoutEffect, useRef, useState } = globalThis.__taomniHost.React;

function sameEdits(first, second) {
  return first.size === second.size && [...first].every(([id, text]) => second.get(id) === text);
}

export function useDocumentDraft(source, createCopy, { concurrentEdits = false, historyLimit = 64, onSaveConflict } = {}) {
  const [history] = useState(() => createDocumentHistory(sameEdits, new Map(), historyLimit));
  const [, refresh] = useState(0);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [output, setOutput] = useState("");
  const [recovered, setRecovered] = useState(Boolean(source.recovered));
  const [draftError, setDraftError] = useState("");
  const task = useRef(null);
  const latest = useRef(null);
  const scope = useRef(null);
  const attempted = useRef(null);
  const saveFocus = useRef(null);
  const checkpoint = useRef(null);
  const pendingDraft = useRef(null);
  const persistedDraft = useRef(source.recovered ?? null);
  const revisionOffset = source.recovered?.revision ?? 0;
  const { value: edits, revision: historyRevision } = history.snapshot();
  const revision = revisionOffset + historyRevision;
  const dirty = history.dirty || recovered;

  function onMutation() {
    refresh((value) => value + 1);
    setError("");
    setOutput("");
  }

  function edit(id, value, original) {
    const next = new Map(history.snapshot().value);
    if (original === value) next.delete(id);
    else next.set(id, value);
    replaceEdits(next);
  }

  function replaceEdits(next) {
    if (task.current && !concurrentEdits) return false;
    if (!history.change(next)) return false;
    onMutation();
    return true;
  }

  function moveHistory(direction) {
    if (task.current && !concurrentEdits) return false;
    const changed = history[direction]();
    if (changed) onMutation();
    return changed;
  }

  function candidate(snapshot) {
    if (checkpoint.current?.revision !== snapshot.revision) {
      checkpoint.current = {
        revision: snapshot.revision,
        bytes: Promise.resolve().then(() => createCopy(snapshot.value)).catch((failure) => {
          if (checkpoint.current?.revision === snapshot.revision) checkpoint.current = null;
          throw failure;
        }),
      };
    }
    return checkpoint.current.bytes;
  }

  function persist(snapshot) {
    const lease = source.drafts;
    const session = scope.current;
    if (!session || !lease) return Promise.resolve(false);
    if (pendingDraft.current?.revision === snapshot.revision) return pendingDraft.current.task;
    const preceding = pendingDraft.current?.task;
    const task = (async () => {
      await preceding?.catch(() => {});
      const bytes = await candidate(snapshot);
      if (scope.current !== session) return false;
      const operations = snapshot.revision === revisionOffset && source.recovered
        ? source.recovered.operations : Math.max(1, snapshot.value.size);
      const acknowledged = await lease.persist(snapshot.revision, operations, bytes);
      if (acknowledged.draftId !== lease.id || acknowledged.revision !== snapshot.revision
        || acknowledged.bytes !== bytes.byteLength) throw new Error("The draft acknowledgement did not match.");
      if (scope.current === session) {
        persistedDraft.current = acknowledged;
        setDraftError("");
      }
      return scope.current === session;
    })().catch((failure) => {
      if (scope.current === session) setDraftError(failure?.message ?? String(failure));
      throw failure;
    }).finally(() => {
      if (pendingDraft.current?.task === task) pendingDraft.current = null;
    });
    pendingDraft.current = { revision: snapshot.revision, task };
    return task;
  }

  async function keep() {
    const session = scope.current;
    while (session && scope.current === session) {
      const snapshot = history.snapshot();
      if (!(await persist({ ...snapshot, revision: revisionOffset + snapshot.revision }))) return false;
      if (history.snapshot().revision === snapshot.revision) return true;
    }
    return false;
  }

  function save({ allowUnedited = false, copy = false, keepError = false, closing } = {}) {
    const original = !copy && source.saveOriginal;
    const session = scope.current;
    if (task.current) {
      if (task.current.original !== Boolean(original)) {
        return task.current.promise.catch(() => {}).then(() =>
          scope.current === session && save({ allowUnedited, copy, keepError, closing }));
      }
      if (closing) task.current.closing = closing;
      return task.current.promise;
    }
    const entry = history.snapshot();
    const snapshot = { ...entry, revision: revisionOffset + entry.revision };
    if (!session || (!original && !source.saveCopy) || (!allowUnedited && !history.dirty && !recovered)) return Promise.resolve(false);
    if (original) saveFocus.current = document.activeElement;
    setSaving(true);
    if (!keepError) setError("");

    const operation = { original: Boolean(original), closing, promise: null };
    operation.promise = Promise.resolve().then(async () => {
      const bytes = await candidate(snapshot);
      if (scope.current !== session) return false;
      if (original) {
        await pendingDraft.current?.task.catch(() => {});
        if (scope.current !== session) return false;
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
        if (persistedDraft.current?.revision <= snapshot.revision) persistedDraft.current = null;
        setRecovered(false);
        setDraftError("");
        setOutput("");
        return !history.dirty;
      }
      const path = await source.saveCopy(bytes);
      if (scope.current !== session || !path) return false;
      if (!source.saveOriginal) {
        if (source.drafts) {
          await pendingDraft.current?.task.catch(() => {});
          if (scope.current !== session) return false;
          const version = persistedDraft.current;
          if (version && version.revision <= snapshot.revision) {
            try {
              await source.drafts.discard(version.draftId, version.revision);
              if (persistedDraft.current === version) persistedDraft.current = null;
            } catch (failure) {
              if (scope.current === session) setDraftError(failure?.message ?? String(failure));
            }
          }
        }
        if (scope.current !== session) return false;
        history.acknowledge(snapshot);
        setRecovered(false);
      }
      setOutput(path);
      return !!source.saveOriginal || !history.dirty;
    }).catch((failure) => {
      if (scope.current === session) {
        const message = failure?.message ?? String(failure);
        if (original && source.openDiskVersion && onSaveConflict && message.startsWith("conflict:")) {
          onSaveConflict(saveFocus.current, operation.closing);
          return false;
        }
        if (!keepError) setError(message);
      }
      throw failure;
    }).finally(() => {
      if (task.current === operation) task.current = null;
      if (scope.current === session) setSaving(false);
    });
    task.current = operation;
    return operation.promise;
  }

  useLayoutEffect(() => {
    const session = {};
    scope.current = session;
    persistedDraft.current = source.recovered ?? null;
    setSaving(false);
    return () => {
      scope.current = null;
      task.current = null;
      attempted.current = null;
      checkpoint.current = null;
      pendingDraft.current = null;
    };
  }, [source]);

  useLayoutEffect(() => {
    latest.current = {
      save,
      keep,
      async discard() {
        await pendingDraft.current?.task.catch(() => {});
        if (source.drafts) {
          const version = (await source.drafts.list()).find((entry) => entry.draftId === source.drafts.id)?.version;
          if (version && !(await source.drafts.discard(version.draftId, version.revision))) {
            throw new Error("The draft revision changed.");
          }
        }
        history.discard();
        setRecovered(false);
        onMutation();
      },
    };
  });

  useLayoutEffect(() => {
    if (!dirty || !source.trackDraft) return;
    return source.trackDraft({
      saveMode: source.saveOriginal ? "original" : "copy",
      save: (closing) => latest.current.save({ closing }),
      discard: () => latest.current.discard(),
      keep: source.drafts ? () => latest.current.keep() : undefined,
    });
  }, [dirty, source]);

  useLayoutEffect(() => {
    if (!source.drafts || saving) return;
    if (!dirty) {
      const owner = scope.current;
      void Promise.resolve(pendingDraft.current?.task).catch(() => {}).then(async () => {
        const version = persistedDraft.current;
        if (scope.current !== owner || history.dirty || !version) return;
        await source.drafts.discard(version.draftId, version.revision);
        if (persistedDraft.current === version) persistedDraft.current = null;
      }).catch((failure) => { if (scope.current === owner) setDraftError(failure?.message ?? String(failure)); });
      return;
    }
    if (revision === revisionOffset) return;
    const timer = window.setTimeout(() => { void latest.current.keep().catch(() => {}); }, 400);
    return () => window.clearTimeout(timer);
  }, [dirty, revision, revisionOffset, saving, source]);

  return {
    edits, revision, dirty, saving, error, output, draftError, edit, replaceEdits, save,
    clearError: () => setError(""), saveFocus: saveFocus.current,
    canUndo: history.canUndo, canRedo: history.canRedo,
    undo: () => moveHistory("undo"), redo: () => moveHistory("redo"),
  };
}
