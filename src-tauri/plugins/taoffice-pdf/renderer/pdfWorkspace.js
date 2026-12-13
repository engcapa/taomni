import { MAX_OFFICE_BYTES } from "../../../crates/taomni-plugin-api/frontend/taofficeLimits.ts";
import { documentFonts } from "../../../crates/taomni-plugin-api/frontend/craft/documentFonts.js";
import { writeCraftSnapshot } from "../../../crates/taomni-plugin-api/frontend/craft/craftSave.js";
import { createDocumentCheckpoint, createDraftTimer } from "../../../crates/taomni-plugin-api/frontend/documentCheckpoint.js";
import { startPdfWorkspace } from "./pdfWorkspaceRuntime.js";

// Each tab imports its own signed renderer URL. The workspace DOM node owns
// the shared instance so a detached window gets its own editor.
const owner = Symbol.for("taomni.taoffice-pdf.workspace.v1");

export function pdfWorkspace(surface) {
  return surface[owner] ??= createWorkspace(surface);
}

function createWorkspace(surface) {
  const records = new Map();
  let runtime, selected, languages;
  let workspaceDocuments = [];
  let selectionVersion = 0;
  let exportsPending = Promise.resolve();
  let opening = 0;
  let remainingFontBytes = 96 << 20;
  let remainingFontRequests = 128;
  const errorText = (error) => String(error?.message ?? error);

  function start() {
    if (runtime) return runtime;
    remainingFontBytes = 96 << 20;
    remainingFontRequests = 128;
    const instance = startPdfWorkspace(surface, (data, frame) => {
      void receive(data, frame, instance).catch((error) => {
        if (runtime === instance && selected) reportError(selected, "runtimeError", error);
      });
    });
    runtime = instance;
    void instance.ready.catch(() => {
      if (runtime !== instance) return;
      runtime = undefined;
      instance.close();
    });
    if (languages) applyLanguage(instance, languages);
    return instance;
  }

  function send(data) {
    return runtime.send(data);
  }

  function reportError(entry, kind, error) {
    if (records.has(entry.key)) entry.notify({ [kind]: errorText(error) });
  }

  function applyLanguage(instance, preferences) {
    void instance.ready.then(() => {
      if (runtime !== instance || languages !== preferences) return;
      return instance.send({ type: "language", languages: preferences }).catch((error) => {
        if (runtime === instance && languages === preferences && selected) reportError(selected, "runtimeError", error);
      });
    }, () => {});
  }

  function applyDocuments(instance, documents, source = selected?.source) {
    void instance.ready.then(() => {
      if (runtime !== instance || workspaceDocuments !== documents) return;
      return instance.send({
        type: "documents",
        documents,
        canClose: Boolean(source?.closeDocument),
        canSwitch: Boolean(source?.switchDocument),
      }).catch(() => {});
    }, () => {});
  }

  function status(entry, phase, message = "") {
    if (!records.has(entry.key)) return;
    entry.phase = phase;
    entry.notify({ phase, message });
    if (selected === entry) {
      const visible = Boolean(entry.activeInFrame);
      runtime?.present(visible || phase === "failed" || phase === "locked" ? phase : "opening", visible);
    }
  }
  function invalidateSelection() {
    selectionVersion++;
    if (selected) {
      selected.activeInFrame = false;
    }
    const phase = selected?.phase;
    runtime?.present(phase === "failed" || phase === "locked" ? phase : "opening", false);
  }
  function activateSelected() {
    const target = selected;
    if (opening || !target || target.doc === undefined) return;
    const version = selectionVersion;
    const current = () => version === selectionVersion && selected === target;
    target.notify({ activationError: "" });
    void send({
      type: "activate",
      key: target.key,
      doc: target.doc,
      canOpen: Boolean(target.source.openDocument),
      canClose: Boolean(target.source.closeDocument),
      canSwitch: Boolean(target.source.switchDocument),
      documents: workspaceDocuments,
    }).then(() => {
      if (!current()) return;
      target.activeInFrame = true;
      status(target, target.phase);
    }).catch((error) => {
      if (current()) reportError(target, "activationError", error);
    });
  }
  function changed(entry) {
    if (entry.source.readOnly || entry.release || !entry.source.trackDraft) return;
    entry.release = entry.source.trackDraft({
      saveMode: entry.source.saveOriginal ? "original" : "copy",
      save: async (closing) => {
        if (closing) entry.closeSave = closing;
        try { return await save(entry, false) && (!closing || !entry.release); }
        finally { if (entry.closeSave === closing) entry.closeSave = undefined; }
      },
      keep: entry.checkpoint ? () => keep(entry) : undefined,
      discard: () => discard(entry),
    });
  }
  async function persist(entry) {
    const revision = entry.draftRevision;
    const generation = entry.generation;
    return entry.checkpoint.persist(revision, revision === entry.source.recovered?.revision
      ? entry.source.recovered.operations : 1, async () => {
      const bytes = await send({ type: "draftSnapshot", key: entry.key, doc: entry.doc, revision: generation });
      if (!(bytes instanceof ArrayBuffer) || !bytes.byteLength || bytes.byteLength > MAX_OFFICE_BYTES) {
        throw new Error("Invalid PDF draft data.");
      }
      return new Uint8Array(bytes);
    });
  }
  function reportDraft(entry, draftError) {
    if (records.has(entry.key)) entry.notify({ draftError });
  }
  function scheduleDraft(entry) {
    if (!entry.checkpoint || !entry.release || (!entry.engineDirty && !entry.needsConfirmation) || entry.saving) {
      entry.draftTimer?.cancel();
      return;
    }
    const generation = entry.generation;
    entry.draftTimer.schedule(() => {
      void persist(entry).then(() => reportDraft(entry, "")).catch((error) => {
        if (generation === entry.generation) reportDraft(entry, error.message ?? String(error));
      });
    });
  }
  async function keep(entry) {
    if (entry.saving) await entry.saving;
    entry.draftTimer.cancel();
    for (let attempt = 0; attempt < 3 && records.has(entry.key); attempt++) {
      const revision = entry.draftRevision;
      try {
        if (!(await persist(entry))) return false;
        if (revision === entry.draftRevision) {
          reportDraft(entry, "");
          return true;
        }
      } catch (error) {
        if (revision === entry.draftRevision) throw error;
      }
    }
    return false;
  }
  function discard(entry, current) {
    entry.draftTimer?.cancel();
    return entry.checkpoint?.discard({ discover: true, current });
  }
  function reconcileClean(entry) {
    if (entry.engineDirty !== false || entry.saving || entry.requested || !entry.release || entry.recovered || entry.needsConfirmation) return;
    const generation = entry.generation;
    const current = () => records.has(entry.key) && generation === entry.generation
      && !entry.engineDirty && !entry.saving && !entry.needsConfirmation;
    void Promise.resolve(discard(entry, current)).then(() => {
      if (!current()) return;
      entry.release?.();
      entry.release = null;
      entry.snapshot = null;
      reportDraft(entry, "");
      status(entry, "ready");
    }).catch((error) => { if (current()) reportDraft(entry, error.message ?? String(error)); });
  }
  async function save(entry, copy) {
    if (entry.doc === undefined || !records.has(entry.key) || entry.source.readOnly) return false;
    if (entry.saving || entry.requested) return copy ? false : entry.saving ?? entry.requested;
    const snapshot = entry.snapshot;
    if (snapshot && (copy !== false || !entry.source.saveOriginal || snapshot.target === "original")) {
      return write(entry, snapshot, copy ? "copy" : snapshot.target);
    }
    entry.lastWrite = null;
    entry.notify({ saveError: "" });
    entry.requested = send({ type: "save", key: entry.key, doc: entry.doc, copy: copy === true })
      .then(() => entry.lastWrite ?? false)
      .catch((error) => { reportError(entry, "saveError", error); return false; })
      .finally(() => { entry.requested = null; reconcileClean(entry); });
    return entry.requested;
  }
  function write(entry, snapshot, target = snapshot.target) {
    if (entry.saving) return entry.saving;
    const opener = surface.ownerDocument.activeElement;
    const closing = entry.closeSave;
    entry.notify({ saveError: "" });
    status(entry, "saving");
    entry.draftTimer?.cancel();
    entry.saving = Promise.resolve(entry.checkpoint?.flush())
      .then(() => records.has(entry.key) && writeCraftSnapshot(entry.source, { ...snapshot, target })).then(async (path) => {
      if (!records.has(entry.key)) return false;
      if (path && target === "original") {
        entry.checkpoint?.acknowledge(snapshot.revision);
        entry.draftRevision = Math.max(entry.draftRevision, snapshot.revision + 1);
        entry.needsConfirmation = true;
      }
      if (!path || entry.generation > snapshot.generation) {
        if (entry.needsConfirmation) changed(entry);
        status(entry, entry.release ? "dirty" : "ready");
        return false;
      }
      if (target === "copy" && entry.source.saveOriginal && !closing) {
        entry.snapshot = null;
        status(entry, entry.release ? "dirty" : "ready");
        return true;
      }
      const clean = await send({ type: "saveAck", key: entry.key, doc: entry.doc, revision: snapshot.generation });
      if (!records.has(entry.key)) return false;
      if (clean) entry.needsConfirmation = false;
      const savedRevision = () => records.has(entry.key) && !(entry.engineDirty && entry.generation > snapshot.generation);
      if (!clean || !savedRevision()) {
        if (entry.needsConfirmation) changed(entry);
        entry.snapshot = null;
        status(entry, entry.release ? "dirty" : "ready");
        return false;
      }
      await discard(entry, savedRevision);
      if (!savedRevision()) {
        status(entry, "dirty");
        return false;
      }
      entry.recovered = false;
      entry.release?.();
      entry.release = null;
      entry.snapshot = null;
      reportDraft(entry, "");
      entry.notify({ saveConflict: null });
      status(entry, "saved");
      return true;
    }).catch((error) => {
      if (!records.has(entry.key)) return false;
      if (entry.needsConfirmation) changed(entry);
      const message = errorText(error);
      if (target === "original" && entry.source.openDiskVersion && message.startsWith("conflict:")) {
        const fromClose = entry.closeSave?.handOffConflict();
        if (fromClose) entry.source.revealSaveConflict?.();
        entry.notify({ saveConflict: {
          returnFocus: !fromClose && selected === entry && opener?.isConnected ? opener : null,
        } });
      } else reportError(entry, "saveError", message);
      status(entry, entry.release ? "dirty" : "ready");
      return false;
    })
      .finally(() => { entry.saving = null; reconcileClean(entry); scheduleDraft(entry); });
    return entry.saving;
  }
  async function receive(data, frame, instance) {
    if (data.type === "font") {
      let bytes = null;
      const validStyle = ["regular", "bold", "italic", "boldItalic"].includes(data.style);
      const validFamily = typeof data.family === "string" && data.family.trim().length > 0 && data.family.length <= 128;
      const reader = selected?.source.readSystemFont
        ?? [...records.values()].find((entry) => entry.source.readSystemFont)?.source.readSystemFont;
      if (runtime === instance && validStyle && validFamily && reader && remainingFontRequests > 0 && remainingFontBytes > 0) {
        remainingFontRequests--;
        const candidate = await reader(data.family, data.style).catch(() => null);
        if (runtime === instance && candidate?.byteLength && candidate.byteLength <= remainingFontBytes) {
          bytes = candidate;
          remainingFontBytes -= bytes.byteLength;
        }
      }
      if (runtime === instance) instance.replyFont(data.id, bytes);
      return;
    }
    if (data.type === "exportPdf") {
      const entry = records.get(data.key);
      if (!entry || selected !== entry || !entry.activeInFrame || runtime !== instance) return;
      const { name, bytes } = data;
      if (entry.source.readOnly || !entry.source.saveCopy || typeof name !== "string" ||
          !/^[^/\\:\x00-\x1f]+\.pdf$/i.test(name) || !(bytes instanceof ArrayBuffer) ||
          bytes.byteLength < 5 || bytes.byteLength > MAX_OFFICE_BYTES ||
          new TextDecoder().decode(new Uint8Array(bytes, 0, 5)) !== "%PDF-") {
        reportError(entry, "saveError", "Invalid PDF export.");
        return;
      }
      // One chooser per output. Never acknowledge an export as a save of the source.
      exportsPending = exportsPending.then(async () => {
        if (runtime !== instance || records.get(data.key) !== entry) return;
        await entry.source.saveCopy(new Uint8Array(bytes), { pdfExportName: name });
      }).catch((error) => reportError(entry, "saveError", error));
      return;
    }
    if (data.type === "chooseDocument") {
      const target = selected;
      if (!target?.activeInFrame || !target.source.openDocument) return;
      target.notify({ openError: "" });
      try { await target.source.openDocument(frame); }
      catch (error) {
        if (records.has(target.key)) target.notify({ openError: String(error.message ?? error) });
      }
    } else if (data.type === "closeDocument") {
      const target = selected;
      if (!target?.activeInFrame || !target.source.closeDocument) return;
      target.source.closeDocument(frame, data.all === true);
    } else if (data.type === "switchDocument") {
      const target = selected;
      if (!target?.activeInFrame || !target.source.switchDocument || typeof data.id !== "string") return;
      target.source.switchDocument(data.id);
    } else if (data.type === "states") {
      for (const { key, dirty, revision } of data.docs) {
        const entry = records.get(key);
        if (!entry || revision < entry.generation || entry.generation === revision && entry.engineDirty === dirty) continue;
        entry.generation = revision;
        entry.engineDirty = dirty;
        if (entry.snapshot?.generation < revision) entry.snapshot = null;
        if ((dirty || entry.needsConfirmation) && !entry.source.readOnly) {
          entry.draftRevision++;
          changed(entry);
          scheduleDraft(entry);
          status(entry, entry.saving ? "saving" : "dirty");
        } else reconcileClean(entry);
      }
    } else if (data.type === "savedBytes") {
      const entry = records.get(data.key);
      if (!entry || entry.saving || data.revision < entry.generation) return;
      if (entry.source.readOnly) {
        status(entry, "readonly");
      } else if (Number.isSafeInteger(data.revision) && data.bytes instanceof ArrayBuffer
        && data.bytes.byteLength && data.bytes.byteLength <= MAX_OFFICE_BYTES) {
        const target = entry.source.saveOriginal && !data.copy ? "original" : "copy";
        entry.snapshot = {
          target, bytes: data.bytes, generation: data.revision, revision: ++entry.draftRevision,
          requestId: crypto.randomUUID(),
        };
        entry.lastWrite = write(entry, entry.snapshot);
      } else {
        reportError(entry, "saveError", "Invalid PDF save data.");
      }
    } else if (data.type === "saveFailure") {
      const entry = records.get(data.key);
      if (entry) reportError(entry, "saveError", data.message);
    }
  }

  async function open(entry) {
    const instance = start();
    const { source } = entry;
    status(entry, "opening");
    try {
      const read = Promise.resolve().then(() => source.read()).then((file) => {
        if (!file.size || file.size > (source.maxOpenBytes ?? MAX_OFFICE_BYTES)) throw Error("Document exceeds the opening limit.");
        return file.arrayBuffer();
      });
      const [, bytes] = await Promise.all([instance.ready, read]);
      if (!records.has(entry.key)) return;
      const fontPlan = source.readSystemFont ? documentFonts(bytes, "pdf") : { families: [], fallbacks: [], styles: [] };
      await finishOpen(entry, instance, { type: "open", key: entry.key, name: source.name, bytes, fontPlan }, [bytes]);
    } catch (error) {
      status(entry, "failed", errorText(error));
    }
  }

  async function finishOpen(entry, instance, request, transfers) {
    // Opening can select a new engine document. Reveal only the latest selected tab.
    opening++;
    invalidateSelection();
    try {
      const doc = await instance.send(request, transfers);
      if (!records.has(entry.key)) {
        await instance.send(doc === null ? { type: "cancelOpen", key: entry.key } : { type: "close", key: entry.key, doc });
        return false;
      }
      if (doc === null) {
        entry.notify({ passwordRejected: request.type === "unlock" });
        status(entry, "locked");
        return false;
      }
      entry.doc = doc;
      if (entry.recovered) changed(entry);
      status(entry, entry.recovered ? "dirty" : "ready");
      return true;
    } finally {
      opening--;
      activateSelected();
    }
  }

  return {
    attach(source, notify) {
      const entry = {
        key: crypto.randomUUID(), source, notify, phase: "opening", generation: -1,
        recovered: Boolean(source.recovered), draftRevision: source.recovered?.revision ?? 0,
        checkpoint: source.drafts && createDocumentCheckpoint({ lease: source.drafts, recovered: source.recovered }),
        draftTimer: source.drafts && createDraftTimer(),
      };
      records.set(entry.key, entry);
      void open(entry);
      return {
        language(preferences) {
          if (preferences === languages) return;
          languages = preferences;
          if (runtime) applyLanguage(runtime, preferences);
        },
        documents(next) {
          if (!Array.isArray(next) || next === workspaceDocuments) return;
          workspaceDocuments = next;
          if (runtime) applyDocuments(runtime, next, selected?.source ?? entry.source);
        },
        select(active) {
          if (Boolean(active) === (selected === entry)) return;
          selected = active ? entry : null;
          invalidateSelection();
          activateSelected();
        },
        retryOpen() {
          if (records.has(entry.key) && entry.phase === "failed") void open(entry);
        },
        async unlock(password) {
          if (entry !== selected || entry.phase !== "locked") return false;
          try {
            return await finishOpen(entry, runtime, { type: "unlock", key: entry.key, password });
          } catch (error) {
            status(entry, "failed", errorText(error));
            return false;
          }
        },
        retryActivation() {
          if (selected === entry) activateSelected();
        },
        retrySave: () => save(entry),
        saveCopy: () => save(entry, true),
        close() {
          records.delete(entry.key);
          entry.draftTimer?.cancel();
          entry.checkpoint?.close();
          entry.release?.();
          if (entry === selected) {
            selected = null;
            invalidateSelection();
          }
          if (records.size) {
            if (entry.doc !== undefined) void send({ type: "close", key: entry.key, doc: entry.doc }).catch(() => {});
            else if (entry.phase === "locked") void send({ type: "cancelOpen", key: entry.key }).catch(() => {});
            return;
          }
          const instance = runtime;
          runtime = undefined;
          instance?.close();
          delete surface[owner];
        },
      };
    },
  };
}
