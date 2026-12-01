import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { openRasterSession } from "./rasterSession.js";

export function useRasterEditing(source) {
  const owner = useRef(null);
  const draft = useRef(null);
  const [attempt, retry] = useState(0);
  const [image, setImage] = useState(null);
  const [history, setHistory] = useState(() => ({ entries: [[]], current: 0, saved: null }));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [output, setOutput] = useState("");
  const initialFormat = source.extension.toLowerCase() === "png" ? "png" : "jpg";
  const [format, setFormat] = useState(initialFormat);
  const edits = history.entries[history.current];
  const dirty = edits !== history.saved && (edits.length > 0 || Boolean(history.saved?.length));

  useEffect(() => {
    const controller = new AbortController();
    const session = { controller, engine: null, busy: false };
    owner.current = session;
    setImage(null);
    setHistory({ entries: [[]], current: 0, saved: null });
    setBusy(true);
    setError("");
    setOutput("");
    void openRasterSession(source, controller.signal).then((engine) => {
      if (controller.signal.aborted) { engine.close(); return; }
      session.engine = engine;
      setImage(engine.initial);
    }).catch((failure) => {
      if (!controller.signal.aborted) setError(failure.message ?? "engine");
    }).finally(() => {
      if (!controller.signal.aborted) setBusy(false);
    });
    return () => {
      controller.abort();
      session.engine?.close();
    };
  }, [source, attempt]);

  async function run(work) {
    const session = owner.current;
    if (!session?.engine || session.busy) return false;
    session.busy = true;
    const current = () => session === owner.current && !session.controller.signal.aborted;
    setBusy(true);
    setError("");
    try {
      return await work(session.engine, current);
    } catch (failure) {
      if (current()) setError(failure.message ?? "engine");
      return false;
    } finally {
      session.busy = false;
      if (current()) setBusy(false);
    }
  }

  function show(next) {
    return run(async (engine, current) => {
      const preview = await engine.render(next.entries[next.current], "preview");
      if (!current()) return false;
      setImage(preview);
      setHistory(next);
      setOutput("");
      return true;
    });
  }

  function edit(action) {
    const entries = [...history.entries.slice(0, history.current + 1), [...edits, action]];
    return show({ ...history, entries, current: entries.length - 1 });
  }

  function save() {
    if (!source.saveCopy) return Promise.resolve(false);
    return run(async (engine, current) => {
      const result = await engine.render(edits, format === "png" ? "png" : "jpeg");
      if (!current()) return false;
      const saved = await source.saveCopy(result.bytes, { extension: format });
      if (!saved || !current()) return false;
      setOutput(saved);
      setHistory({ ...history, saved: edits });
      return true;
    });
  }

  useLayoutEffect(() => { draft.current = save; });
  useLayoutEffect(() => {
    if (!dirty || !source.trackDraft) return;
    return source.trackDraft({ saveMode: "copy", save: () => draft.current(), discard: () => {} });
  }, [source, dirty]);

  return {
    image, busy, error, output, dirty, format, setFormat, save, edit,
    retry: () => retry((value) => value + 1),
    canEdit: Boolean(source.saveCopy) && edits.length < 64,
    canUndo: history.current > 0,
    canRedo: history.current + 1 < history.entries.length,
    undo: () => show({ ...history, current: history.current - 1 }),
    redo: () => show({ ...history, current: history.current + 1 }),
  };
}
