import { applyFormValue, loadForm, MAX_EXPORTED_BYTES, originalValue } from "./pdfForms.js";
import { sameLayout } from "./pdfEditorState.js";
import { pdfHostActions } from "./pdfHost.js";

const { React } = globalThis.__taomniHost;
const { useEffect, useLayoutEffect, useMemo, useRef, useState } = React;

const EMPTY_MARKUP = new Map();
const EMPTY_LAYOUT = [];
const NO_PROTECTION = Object.freeze({});

export function usePdfForms(pdf, source, label, saveAction, onPreviewChange, pages, engine, nativeWrite, onRewritten) {
  const [loaded, setLoaded] = useState(null);
  const [values, setValues] = useState(new Map());
  const saved = useRef(new Map());
  const [layoutDraft, setLayout] = useState(null);
  const layout = layoutDraft ?? pages;
  const [markup, setMarkup] = useState(EMPTY_MARKUP);
  const [protection, setProtection] = useState(NO_PROTECTION);
  const savedPages = useRef(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [status, setStatus] = useState("");
  const [savedCopy, setSavedCopy] = useState(false);
  const [requiresReload, setRequiresReload] = useState(false);
  const job = useRef(null);
  const live = useRef(null);
  const releaseDraft = useRef(null);
  const actions = useRef(null);
  const nextRevision = useRef(0);
  const attempt = useRef(null);
  const saveFocus = useRef(null);
  const model = loaded?.pdf === pdf ? loaded : null;
  const host = engine?.host;
  const hostCanWrite = host && !host.info.signed && !host.info.readOnlyReason;
  const writable = Boolean(source.saveCopy && source.trackDraft && !requiresReload && (!nativeWrite || hostCanWrite));
  const canEdit = writable && Boolean(model && (host ? host.info.canFill : model.editable) && !model.signed);
  const canAssemble = writable && Boolean(model && (host ? host.info.canAssemble : model.pageEditable) && !model.signed);
  const canAnnotate = writable && Boolean(model && (host ? host.info.canAnnotate : model.pageEditable) && !model.signed);
  const canProtect = writable && Boolean(model && host?.info.canModify && !model.signed);
  const markCount = (host?.info.redactionMarks ?? 0) + layout.reduce((count, { number }) =>
    count + (markup.get(number) ?? []).filter(({ kind }) => kind === "redact").length, 0);
  const canEditPages = canAssemble || canAnnotate || canProtect;
  const original = Boolean(hostCanWrite && source.saveOriginal && (canEdit || canEditPages));
  const savedLayout = savedPages.current?.layout ?? pages;
  const formDirty = canEdit && model.fields.some((field) => {
    const original = originalValue(field);
    return (values.get(field.name) ?? original) !== (saved.current.get(field.name) ?? original);
  });
  const fields = useMemo(() => {
    const positions = new Map(layout.map(({ number }, index) => [number, index + 1]));
    return (model?.fields ?? []).flatMap((field) => {
      const widget = field.widgets.find((item) => positions.has(item.page + 1));
      return widget ? [{ ...field, visiblePage: positions.get(widget.page + 1), sourcePage: widget.page + 1 }] : [];
    });
  }, [model, layout]);
  const pagesDirty = canEditPages && (!sameLayout(layout, savedLayout) || markup !== (savedPages.current?.markup ?? EMPTY_MARKUP));
  const rewrite = canProtect && (protection.redact || protection.sanitize);
  const dirty = formDirty || pagesDirty || Boolean(rewrite);

  useLayoutEffect(() => {
    const owner = { pdf };
    live.current = owner;
    setValues(new Map());
    saved.current = new Map();
    setLayout(null);
    setMarkup(EMPTY_MARKUP);
    setProtection(NO_PROTECTION);
    savedPages.current = null;
    setStatus("");
    setSavedCopy(false);
    setRequiresReload(false);
    setError("");
    setSaving(false);
    job.current = null;
    attempt.current = null;
    nextRevision.current = 0;
    if (!pdf) return;
    void loadForm(pdf).then((result) => {
      if (live.current === owner) setLoaded({ ...result, pdf });
    }).catch(() => { if (live.current === owner) setLoaded(null); });
    return () => {
      live.current = null;
      releaseDraft.current?.();
      releaseDraft.current = null;
    };
  }, [pdf, source]);

  function changed() {
    nextRevision.current++;
    setError("");
    setStatus("");
  }

  function change(field, value) {
    if (job.current || !canEdit || !field.editable) return;
    setValues((previous) => new Map(previous).set(field.name, value));
    applyFormValue(pdf.annotationStorage, field, value);
    onPreviewChange();
    changed();
  }

  function changeLayout(next) {
    if (!canAssemble || job.current) return;
    setLayout(next);
    changed();
  }

  function addMarkup(number, annotation) {
    if (!canAnnotate || job.current || (annotation.kind === "redact" && !canProtect)) return;
    setMarkup((previous) => new Map(previous).set(number, [...(previous.get(number) ?? []), annotation]));
    changed();
  }

  function requestProtection(action) {
    if (!canProtect || job.current || (action === "redact" && !markCount)) return;
    setProtection((previous) => ({ ...previous, [action]: true }));
    changed();
  }

  function cancelProtection() {
    if (job.current) return;
    setProtection(NO_PROTECTION);
    changed();
  }

  const canUndoMarkup = (number) =>
    (markup.get(number)?.length ?? 0) > (savedPages.current?.markup.get(number)?.length ?? 0);
  function undoMarkup(number) {
    if (!canAnnotate || job.current || !canUndoMarkup(number)) return;
    const next = new Map(markup);
    const remaining = next.get(number).slice(0, -1);
    if (remaining.length) next.set(number, remaining);
    else next.delete(number);
    setMarkup(next.size ? next : EMPTY_MARKUP);
    changed();
  }

  function save({ copy = false, keepError = false } = {}) {
    if (job.current) return job.current;
    if (!dirty || !writable) return Promise.resolve(false);
    const owner = live.current;
    const writeOriginal = original && !copy;
    const revision = nextRevision.current;
    if (writeOriginal) saveFocus.current = document.activeElement;
    setSaving(true);
    if (!keepError) setError("");
    setStatus("");
    const task = (async () => {
      try {
        let bytes;
        if (host) {
          const baseline = original
            ? { layout: savedLayout, values: saved.current, markup: savedPages.current?.markup ?? EMPTY_MARKUP }
            : { layout: pages, values: EMPTY_MARKUP, markup: EMPTY_MARKUP };
          const edits = pdfHostActions(baseline, { layout, values, markup, protection }, model.fields);
          bytes = await host.snapshot(edits, revision);
        } else {
          bytes = await compatibilityBytes(pdf, values, layout, pages, markup);
        }
        if (live.current !== owner) return false;
        if (bytes.length > MAX_EXPORTED_BYTES) throw new Error(label("PDF 副本超过 32 MiB。", "The PDF copy exceeds 32 MiB."));
        if (writeOriginal) {
          if (attempt.current?.revision !== revision) attempt.current = { revision, requestId: crypto.randomUUID() };
          const request = attempt.current;
          const receipt = await source.saveOriginal({ ...request, bytes });
          if (live.current !== owner) return false;
          if (receipt.requestId !== request.requestId || receipt.revision !== revision) {
            throw new Error("uncertain: Invalid save confirmation");
          }
          let acknowledgementError = null;
          try { await host.markSaved(); }
          catch {
            try { await host.markSaved(); }
            catch (error) { acknowledgementError = error; }
          }
          if (live.current !== owner) return false;
          if (acknowledgementError) {
            setRequiresReload(true);
            setError(label("原文件已保存。请重新打开 PDF 以继续编辑。", "The original was saved. Reopen the PDF to continue editing."));
          }
          attempt.current = null;
          saved.current = new Map(values);
          savedPages.current = { layout, markup };
          setSavedCopy(false);
          setStatus(label(`已保存 ${source.name}`, `Saved ${source.name}`));
          if (rewrite) onRewritten(bytes);
          return true;
        }
        const path = await source.saveCopy(bytes);
        if (!path) return false;
        if (live.current === owner) {
          if (!original) {
            saved.current = new Map(values);
            savedPages.current = { layout, markup };
          }
          setSavedCopy(true);
          setStatus(label(`已保存副本 ${path}`, `Saved copy ${path}`));
        }
        return true;
      } catch (reason) {
        if (live.current === owner && !keepError) setError(reason?.message ?? String(reason));
        throw reason;
      } finally {
        if (live.current === owner) {
          job.current = null;
          setSaving(false);
        }
      }
    })();
    job.current = task;
    return task;
  }

  function discard() {
    if (job.current || !model) return;
    for (const field of model.fields) {
      applyFormValue(pdf.annotationStorage, field, saved.current.get(field.name) ?? originalValue(field));
    }
    setValues(new Map(saved.current));
    setLayout(savedPages.current?.layout ?? null);
    setMarkup(savedPages.current?.markup ?? EMPTY_MARKUP);
    setProtection(NO_PROTECTION);
    onPreviewChange();
    changed();
  }

  useLayoutEffect(() => {
    actions.current = { save, discard };
    saveAction.current = dirty ? () => actions.current.save() : null;
    if (dirty && !releaseDraft.current) {
      releaseDraft.current = source.trackDraft({
        saveMode: original ? "original" : "copy",
        save: () => actions.current.save(),
        discard: () => actions.current.discard(),
      });
    } else if (!dirty) {
      releaseDraft.current?.();
      releaseDraft.current = null;
    }
  });

  useEffect(() => () => { saveAction.current = null; }, [saveAction]);
  return { fields, values, dirty, error, status, savedCopy, saving, original, canEdit, canEditPages,
    canAssemble, canAnnotate, canProtect, markCount, protection, requestProtection, cancelProtection,
    canUndoMarkup, change, save, saveFocus: saveFocus.current,
    clearError: () => setError(""), layout: layout ?? EMPTY_LAYOUT, markup, changeLayout, addMarkup, undoMarkup };
}

async function compatibilityBytes(pdf, values, layout, pages, markup) {
  const bytes = values.size ? await pdf.saveDocument() : await pdf.getData();
  if (!markup.size && sameLayout(layout, pages)) return bytes;
  const { savePdfPageEdits } = await import("./pdfPageEdits.js");
  return savePdfPageEdits(bytes, layout, markup);
}
