import { createDocumentCheckpoint } from "../../../crates/taomni-plugin-api/frontend/documentCheckpoint.js";
import { applyFormValue, loadForm, MAX_EXPORTED_BYTES, originalValue } from "./pdfForms.js";
import { detachPages, NO_DETACHED_PAGES, sameLayout } from "./pdfEditorState.js";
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
  const [detached, setDetached] = useState(NO_DETACHED_PAGES);
  const [exporting, setExporting] = useState(false);
  const layout = layoutDraft ?? pages;
  const [markup, setMarkup] = useState(EMPTY_MARKUP);
  const [protection, setProtection] = useState(NO_PROTECTION);
  const savedPages = useRef(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [status, setStatus] = useState("");
  const [savedCopy, setSavedCopy] = useState(false);
  const [requiresReload, setRequiresReload] = useState(false);
  const [recovered, setRecovered] = useState(Boolean(source.recovered));
  const [draftError, setDraftError] = useState("");
  const job = useRef(null);
  const live = useRef(null);
  const releaseDraft = useRef(null);
  const actions = useRef(null);
  const nextRevision = useRef(0);
  const revisionSource = useRef(null);
  const baselineRevision = useRef(0);
  const attempt = useRef(null);
  const saveFocus = useRef(null);
  const model = loaded?.pdf === pdf ? loaded : null;
  const host = engine?.host;
  const hostCanWrite = host && !host.info.signed && !host.info.readOnlyReason;
  const writable = Boolean(source.saveCopy && source.trackDraft && !requiresReload && (!nativeWrite || hostCanWrite));
  const canEdit = writable && Boolean(model && (host ? host.info.canFill : model.editable) && !model.signed);
  const canAssemble = writable && Boolean(model && (host ? host.info.canAssemble : model.pageEditable) && !model.signed);
  const canExtract = canAssemble && (!host || host.info.canExtract);
  const canAnnotate = writable && Boolean(model && (host ? host.info.canAnnotate : model.pageEditable) && !model.signed);
  const canProtect = writable && Boolean(model && host?.info.canModify && !model.signed);
  const markCount = (host?.info.redactionMarks ?? 0) + layout.reduce((count, { number }) =>
    count + (markup.get(number) ?? []).filter(({ kind }) => kind === "redact").length, 0);
  const canEditPages = canAssemble || canAnnotate || canProtect;
  const original = Boolean(hostCanWrite && source.saveOriginal && (canEdit || canEditPages));
  const draftEnabled = Boolean(source.drafts && writable && (original || (!nativeWrite && canEdit)));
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
  const dirty = (recovered && draftEnabled) || formDirty || pagesDirty || Boolean(rewrite);

  useLayoutEffect(() => {
    const checkpoint = createDocumentCheckpoint({ lease: source.drafts, recovered: source.recovered });
    const owner = { pdf, checkpoint, snapshot: null };
    live.current = owner;
    setValues(new Map());
    saved.current = new Map();
    setLayout(null);
    setDetached(NO_DETACHED_PAGES);
    setExporting(false);
    setMarkup(EMPTY_MARKUP);
    setProtection(NO_PROTECTION);
    savedPages.current = null;
    setStatus("");
    setSavedCopy(false);
    setRequiresReload(false);
    setError("");
    setDraftError("");
    setSaving(false);
    job.current = null;
    attempt.current = null;
    if (revisionSource.current !== source) {
      revisionSource.current = source;
      nextRevision.current = source.recovered?.revision ?? 0;
      baselineRevision.current = nextRevision.current;
      setRecovered(Boolean(source.recovered));
    }
    if (pdf) void loadForm(pdf).then((result) => {
      if (live.current === owner) setLoaded({ ...result, pdf });
    }).catch(() => { if (live.current === owner) setLoaded(null); });
    return () => {
      checkpoint.close();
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

  function removePage(number) {
    if (!canAssemble || job.current) return;
    const update = detachPages(layout, detached, number, "remove");
    if (!update) return;
    setDetached(update.detached);
    changeLayout(update.remaining);
    return update.remaining;
  }

  function mergePages() {
    if (!canAssemble || job.current || !(detached.removed.length || detached.split.length)) return;
    changeLayout([...layout, ...detached.removed, ...detached.split]);
    setDetached(NO_DETACHED_PAGES);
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

  function fromCurrentSnapshot(owner, read) {
    const task = Promise.resolve(owner.snapshot).catch(() => {}).then(async () => {
      if (live.current !== owner) throw new DOMException("PDF closed", "AbortError");
      const bytes = await read();
      if (bytes.length > MAX_EXPORTED_BYTES) throw new Error(label("PDF 副本超过 512 MiB。", "The PDF copy exceeds 512 MiB."));
      return bytes;
    }).finally(() => { if (owner.snapshot === task) owner.snapshot = null; });
    owner.snapshot = task;
    return task;
  }

  function nativeActions() {
    const baseline = original
      ? { layout: savedLayout, values: saved.current, markup: savedPages.current?.markup ?? EMPTY_MARKUP }
      : { layout: pages, values: EMPTY_MARKUP, markup: EMPTY_MARKUP };
    return pdfHostActions(baseline, { layout, values, markup, protection }, model.fields);
  }

  function candidate(owner, revision) {
    return fromCurrentSnapshot(owner, () => host
      ? host.snapshot(nativeActions(), revision)
      : compatibilityBytes(pdf, values, layout, pages, markup));
  }

  async function exportPages(number, operation) {
    const owner = live.current;
    if (!owner || !canExtract || job.current || rewrite || markCount) return null;
    const update = detachPages(layout, detached, number, operation);
    if (!update) return null;
    const revision = nextRevision.current;
    setExporting(true);
    const task = (async () => {
      try {
        const bytes = await fromCurrentSnapshot(owner, () => host
          ? host.extract(nativeActions(), revision, update.part.map(({ number }) => number))
          : compatibilityBytes(pdf, values, update.part, pages, markup, true));
        if (live.current !== owner) return null;
        const path = await source.saveCopy(bytes);
        if (!path || live.current !== owner) return null;
        setLayout(update.remaining);
        setDetached(update.detached);
        changed();
        setSavedCopy(true);
        setStatus(label(`已保存副本 ${path}`, `Saved copy ${path}`));
        return update.remaining;
      } finally {
        if (live.current === owner) {
          job.current = null;
          setExporting(false);
        }
      }
    })();
    job.current = task.then(() => false, () => false);
    return task;
  }

  async function keep() {
    const owner = live.current;
    try {
      while (owner && live.current === owner && !job.current) {
        const snapshot = actions.current;
        if (!snapshot?.dirty) return true;
        const { revision, operations, read, protection } = snapshot;
        if (!(await owner.checkpoint.persist(revision, operations, read, protection))) return false;
        if (revision !== nextRevision.current) continue;
        setDraftError("");
        return true;
      }
    } catch (failure) {
      if (live.current === owner) {
        const message = failure?.message ?? String(failure);
        setDraftError(message.includes("VAULT_LOCKED")
          ? label("请先解锁保险库，再重试保留草稿。", "Unlock Vault and retry keeping the draft.") : message);
      }
      throw failure;
    }
    return false;
  }

  function save({ copy = false, keepError = false } = {}) {
    if (job.current) return job.current;
    if (!dirty || !writable) return Promise.resolve(false);
    const owner = live.current;
    if (!owner) return Promise.resolve(false);
    const writeOriginal = original && !copy;
    const revision = nextRevision.current;
    if (writeOriginal) saveFocus.current = document.activeElement;
    setSaving(true);
    if (!keepError) setError("");
    setStatus("");
    const task = (async () => {
      try {
        const bytes = await owner.checkpoint.bytes(revision, () => candidate(owner, revision));
        if (live.current !== owner) return false;
        if (writeOriginal) {
          await owner.checkpoint.flush();
          if (live.current !== owner) return false;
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
          owner.checkpoint.acknowledge(revision);
          baselineRevision.current = revision;
          setRecovered(false);
          setDraftError("");
          saved.current = new Map(values);
          savedPages.current = { layout, markup };
          setSavedCopy(false);
          setStatus(label(`已保存 ${source.name}`, `Saved ${source.name}`));
          if (rewrite || layout.length !== savedLayout.length) onRewritten(bytes);
          return true;
        }
        const path = await source.saveCopy(bytes);
        if (!path) return false;
        if (live.current === owner) {
          if (!original) {
            saved.current = new Map(values);
            savedPages.current = { layout, markup };
            setRecovered(false);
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

  async function discard() {
    if (job.current || !model) return;
    const owner = live.current;
    await owner?.checkpoint.discard({ discover: true });
    if (live.current !== owner) return;
    for (const field of model.fields) {
      applyFormValue(pdf.annotationStorage, field, saved.current.get(field.name) ?? originalValue(field));
    }
    setValues(new Map(saved.current));
    setLayout(savedPages.current?.layout ?? null);
    setDetached(NO_DETACHED_PAGES);
    setMarkup(savedPages.current?.markup ?? EMPTY_MARKUP);
    setProtection(NO_PROTECTION);
    setRecovered(false);
    onPreviewChange();
    changed();
  }

  useLayoutEffect(() => {
    const owner = live.current;
    const revision = nextRevision.current;
    const operations = Math.max(1, revision - baselineRevision.current + (recovered ? source.recovered?.operations ?? 0 : 0));
    actions.current = { save, discard, keep, dirty, revision, operations, read: () => candidate(owner, revision),
      protection: host?.info.encrypted === false ? "unencrypted-pdf" : undefined };
    saveAction.current = dirty ? () => actions.current.save() : null;
    if (dirty && !releaseDraft.current) {
      releaseDraft.current = source.trackDraft({
        saveMode: original ? "original" : "copy",
        save: () => actions.current.save(),
        discard: () => actions.current.discard(),
        keep: draftEnabled ? () => actions.current.keep() : undefined,
      });
    } else if (!dirty) {
      releaseDraft.current?.();
      releaseDraft.current = null;
    }
  });

  useEffect(() => {
    const owner = live.current;
    if (!draftEnabled || !owner || saving || exporting) return;
    if (!dirty) {
      void owner.checkpoint.discard({ current: () => !actions.current?.dirty && !job.current }).catch((failure) => {
        if (live.current === owner) setDraftError(failure.message);
      });
      return;
    }
    if (nextRevision.current === (source.recovered?.revision ?? 0)) return;
    const timer = setTimeout(() => { void actions.current.keep().catch(() => {}); }, 400);
    return () => clearTimeout(timer);
  }, [dirty, nextRevision.current, draftEnabled, saving, exporting, source]);

  useEffect(() => () => { saveAction.current = null; }, [saveAction]);
  return { fields, values, dirty, error, draftError, status, savedCopy, saving: saving || exporting, original, canEdit, canEditPages,
    canAssemble, canExtract, exporting, detached, exportPages, removePage, mergePages, encrypted: Boolean(host?.info.encrypted),
    canAnnotate, canProtect, markCount, protection, requestProtection, cancelProtection,
    canUndoMarkup, change, save, saveFocus: saveFocus.current,
    clearError: () => setError(""), layout: layout ?? EMPTY_LAYOUT, markup, changeLayout, addMarkup, undoMarkup };
}

async function compatibilityBytes(pdf, values, layout, pages, markup, standalone = false) {
  const bytes = values.size ? await pdf.saveDocument() : await pdf.getData();
  if (!markup.size && sameLayout(layout, pages)) return bytes;
  const { savePdfPageEdits } = await import("./pdfPageEdits.js");
  return savePdfPageEdits(bytes, layout, markup, { standalone });
}
