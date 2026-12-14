import { documentFonts, scriptFallbackFamilies } from "./documentFonts.js";
import { craftSaveTarget, writeCraftExport, writeCraftSnapshot } from "./craftSave.js";
import { CraftConversionNotice } from "./CraftConversionNotice.jsx";
import { createCraftDrafts } from "./craftDrafts.js";
import { acquireCraftRuntime } from "./craftRuntime.js";
import { WorkspaceFileSlot } from "../ui/WorkspaceFileSlot.js";
import { Button } from "../ui/Button";
import { DocumentSaveConflict } from "../ui/DocumentSaveConflict.jsx";
import { MAX_OFFICE_BYTES } from "../taofficeLimits.ts";

const { React, i18n } = globalThis.__taomniHost;
const { useEffect, useRef, useState } = React;
const asset = (name) => new URL(name, import.meta.url).href;

function fontPayloadKey(buffer) {
  const view = new Uint8Array(buffer);
  const len = view.byteLength;
  let h1 = 0x811c9dc5;
  let h2 = 0x9e3779b1;
  const sample = (start, count) => {
    const end = Math.min(len, start + count);
    for (let i = start; i < end; i++) {
      h1 = Math.imul(h1 ^ view[i], 0x01000193);
      h2 = Math.imul(h2 ^ view[i], 0x85ebca6b);
    }
  };
  sample(0, 512);
  if (len > 1024) sample(len >> 1, 512);
  if (len > 512) sample(len - 512, 512);
  return `${len}:${h1 >>> 0}:${h2 >>> 0}`;
}

export function craftViewer(editor) {
  return function DocumentViewer(props) {
    const Compatibility = editor.compatibility;
    if (Compatibility && props.document.extension !== editor.extension) return <Compatibility {...props} />;
    return <CraftDocument source={props.document} editor={editor} active={props.active}
      api={props.api} workspaceDocuments={props.workspaceDocuments} />;
  };
}

function CraftDocument({ source, editor, active = true, api, workspaceDocuments }) {
  const locale = (i18n.useDocumentLocale ?? (() => i18n.useLocale().locale))();
  const languages = i18n.useDocumentLanguages?.() ?? locale;
  const preferredLanguages = useRef(languages);
  preferredLanguages.current = languages;
  const currentDocuments = useRef(workspaceDocuments ?? []);
  currentDocuments.current = workspaceDocuments ?? [];
  const zh = locale === "zh-CN";
  const label = (chinese, english) => zh ? chinese : english;
  const converted = Boolean(editor.convert && ![editor.extension, "docm"].includes(source.extension));
  const toolbarKey = ["docx", "pptx"].includes(editor.extension)
    ? `taomni.taoffice.toolbar.${editor.extension}.v1` : undefined;
  const frame = useRef(null);
  const session = useRef(null);
  const conversionFocus = useRef(null);
  const activePane = useRef(active);
  activePane.current = active;
  const [retry, restart] = useState(0);
  const [status, setStatus] = useState({ phase: "opening" });
  const [openError, setOpenError] = useState("");
  const [receipt, setReceipt] = useState(null);
  const [exportError, setExportError] = useState("");
  const [copiedExportError, setCopiedExportError] = useState(null);
  const [saveConflict, setSaveConflict] = useState(null);
  const [copyOnly, setCopyOnly] = useState(false);
  const [draftError, setDraftError] = useState("");
  const [documentsError, setDocumentsError] = useState("");
  const documentsVersionRef = useRef(0);
  useEffect(() => {
    const el = frame.current;
    const view = el.ownerDocument.defaultView;
    const abort = new AbortController();
    let port, runtime, releaseDraft, request, pending, writing, exporting, closeSave;
    let engineState, confirmation;
    let needsConfirmation = false;
    let revision = source.recovered?.revision ?? 0;
    let serial = revision;
    let draftEdit = revision;
    let draftRevision = revision;
    let recovered = Boolean(source.recovered);
    let opened = false;
    let savedCopy;
    let openingCopy = false;
    setReceipt(null);
    async function openCopy() {
      if (!source.openLastCopy || !live() || !activePane.current || openingCopy) return;
      openingCopy = true;
      setOpenError("");
      try {
        await source.openLastCopy();
      } catch (error) {
        if (live()) setOpenError(label("副本已保存，打开失败。", "Copy saved, but could not open it.") + " " + (error.message ?? String(error)));
      } finally {
        openingCopy = false;
      }
    }
    let fontRequests = new Set();
    const loadedFallbackScripts = new Set();
    const chargedFontPayloads = new Set();
    let remainingFontBytes = 96 << 20;
    const live = () => !abort.signal.aborted;
    const update = (phase, message = "") => { if (live()) setStatus({ phase, message }); };
    // The sandbox process can die during WASM compilation (e.g. the WebKit
    // JIT exhausting its allocator on a very large module); no further port
    // traffic arrives after that. Re-arm on every port message so slow but
    // progressing startups are not cut off, while a dead sandbox reaches the
    // failed phase (with Retry) instead of freezing on the opening frame.
    const openingTimeoutMs = () => {
      try {
        const override = Number(view.localStorage.getItem("taomni.craftOpeningTimeoutMs"));
        return Number.isFinite(override) && override >= 250 && override <= 600000 ? override : 60000;
      } catch { return 60000; }
    };
    let openingTimer;
    const armOpeningWatchdog = () => {
      clearTimeout(openingTimer);
      openingTimer = setTimeout(() => {
        if (!opened && live()) update("failed", label("编辑器启动超时，编辑器进程可能已退出。", "Editor startup timed out. The editor process may have exited."));
      }, openingTimeoutMs());
    };
    armOpeningWatchdog();
    const limit = Math.min(source.maxOpenBytes ?? MAX_OFFICE_BYTES, MAX_OFFICE_BYTES);

    const writable = !source.readOnly && Boolean(source.trackDraft && source.saveCopy);
    const canChoosePicture = writable && editor.extension === "pptx" && Boolean(source.choosePicture);
    let choosingPicture = false;
    const revisioned = ["xlsx", "docx", "pptx"].includes(editor.extension);
    const reportDraft = (error) => { if (live()) setDraftError(error); };
    const drafts = writable && source.drafts && revisioned
      ? createCraftDrafts(source, (message) => port.postMessage(message), reportDraft) : null;
    let canSaveOriginal = Boolean(source.saveOriginal) && source.extension === editor.extension;
    let requiresCopy = false;
    function guard() {
      if (writable && !releaseDraft) releaseDraft = source.trackDraft({
        saveMode: canSaveOriginal ? "original" : "copy",
        save: saveTrackedDraft,
        keep: drafts ? keepDraft : undefined,
        discard: () => drafts?.discard(),
      });
    }
    function scheduleDraft() {
      if (drafts && releaseDraft && !writing && (engineState?.dirty || recovered)) drafts.schedule(draftRevision, engineState);
    }
    async function keepDraft() {
      if (writing) await writing;
      drafts.cancel();
      for (let attempt = 0; attempt < 3 && live(); attempt++) {
        const retained = draftRevision;
        try {
          if (!(await drafts.persist(retained, engineState, true))) return false;
          if (retained === draftRevision) {
            reportDraft("");
            return true;
          }
        } catch (error) {
          if (retained === draftRevision && !error.retryOnEdit) throw error;
        }
      }
      throw new Error(label("草稿在保留期间发生修改，请重试。", "The draft changed while being kept. Retry to keep the latest edits."));
    }
    function clearCleanDraft() {
      if (!releaseDraft || writing || request || recovered || needsConfirmation || engineState?.dirty !== false) return;
      const cleanRevision = revision;
      const current = () => live() && revision === cleanRevision && engineState?.dirty === false && !writing && !request;
      void Promise.resolve(drafts?.discard(current)).then(() => {
        if (!current()) return;
        pending = null;
        releaseDraft?.();
        releaseDraft = undefined;
        reportDraft("");
        setSaveConflict(null);
        update("ready");
      }).catch((error) => { if (current()) reportDraft(error.message ?? String(error)); });
    }
    async function saveTrackedDraft(closing) {
      if (!closing) return (await save()) === true;
      closeSave = closing;
      try {
        let result = await save();
        for (let retry = 0; result === "newer-edit" && retry < 2; retry++) result = await save();
        if (result === "newer-edit") {
          throw new Error(label("保存期间文档仍在修改，请再次保存。", "The document kept changing during save. Save again to close it."));
        }
        return result === true;
      } finally {
        if (closeSave === closing) closeSave = undefined;
      }
    }
    function settle(ok) {
      if (!request) return;
      clearTimeout(request.timer);
      request.resolve(ok);
      request = undefined;
    }
    function observeRevision({ docUid, epoch, dirty }) {
      if (!opened || !revisioned || !Number.isSafeInteger(docUid) || !Number.isSafeInteger(epoch)) return false;
      if (engineState && (engineState.docUid !== docUid || engineState.epoch > epoch)) return false;
      if (engineState?.docUid !== docUid || engineState.epoch !== epoch || dirty === true && !engineState.dirty) revision++;
      engineState = { docUid, epoch, dirty: dirty ?? engineState?.dirty };
      if (drafts && dirty && draftEdit !== revision) {
        draftEdit = revision;
        draftRevision = ++serial;
      }
      return true;
    }
    function confirmEngineSave(snapshot) {
      if (!snapshot.engine) return true;
      return new Promise((resolve) => {
        const finish = (clean) => {
          clearTimeout(timer);
          confirmation = undefined;
          resolve(clean);
        };
        const timer = setTimeout(() => finish(false), 6000);
        confirmation = { id: snapshot.requestId, finish };
        port.postMessage({ type: "saveAck", id: snapshot.requestId, ...snapshot.engine });
      });
    }
    function save(copy = false, focusTarget = el.ownerDocument.activeElement) {
      if (!writable || !opened || !live()) return Promise.resolve(false);
      if (exporting) return exporting.then(() => save(copy, focusTarget));
      if (writing) return writing;
      if (request) return request.promise;
      const focus = focusTarget ?? el.ownerDocument.activeElement;
      if (!converted && pending && pending.edit === revision) {
        const target = !copy && canSaveOriginal ? "original" : "copy";
        if (pending.target !== target) pending = { ...pending, target };
        return write(pending, focus);
      }
      let resolve;
      const promise = new Promise((done) => { resolve = done; });
      const timer = setTimeout(() => { settle(false); update("error", "The editor did not return a document."); }, 30000);
      const id = crypto.randomUUID();
      request = { promise, resolve, timer, copy, focus, id };
      update("saving");
      port.postMessage({ type: "save", id });
      return promise;
    }
    async function write(snapshot, focus) {
      while (writing) await writing;
      if (!live() || pending !== snapshot) return false;
      const preserveDraft = snapshot.target === "copy" && canSaveOriginal && Boolean(releaseDraft);
      if (!converted) guard();
      update("saving");
      drafts?.cancel();
      let confirmed = false;
      const task = Promise.resolve(drafts?.flush()).then(() => live() && writeCraftSnapshot(source, snapshot)).then(async (path) => {
        if (!live()) return false;
        if (!path) {
          if (releaseDraft) update("dirty");
          else update(savedCopy ? "saved" : "ready", savedCopy);
          return false;
        }
        if (converted) {
          savedCopy = path;
          setReceipt({ source, path });
        }
        if (drafts && snapshot.target === "original") {
          drafts.acknowledge(snapshot.revision);
          if (draftRevision <= snapshot.revision) draftRevision = ++serial;
        }
        if (snapshot.target === "original" && snapshot.engine) needsConfirmation = true;
        if (snapshot !== pending || snapshot.edit !== revision) {
          update("dirty");
          return "newer-edit";
        }
        if (preserveDraft) {
          // A copy leaves the local document's baseline and close guard in place.
          update("dirty", path);
          return true;
        }
        if (!(await confirmEngineSave(snapshot))) {
          if (pending === snapshot) pending = null;
          update("dirty");
          return "newer-edit";
        }
        confirmed = true;
        needsConfirmation = false;
        if (!live() || snapshot !== pending || snapshot.edit !== revision) {
          update("dirty");
          return "newer-edit";
        }
        if (drafts && snapshot.target === "copy") {
          await drafts.discard(() => live() && snapshot.edit === revision);
          if (!live() || snapshot.edit !== revision) return "newer-edit";
        }
        recovered = false;
        reportDraft("");
        releaseDraft?.();
        releaseDraft = undefined;
        pending = null;
        setSaveConflict(null);
        update("saved", path);
        if (snapshot.continueEditing && !closeSave && activePane.current) await openCopy();
        return true;
      }).catch((error) => {
        if (!live()) return false;
        const message = error?.message ?? String(error);
        if (snapshot.target === "original" && source.openDiskVersion && message.startsWith("conflict:")) {
          const { activeElement, body } = el.ownerDocument;
          const fromClose = closeSave?.handOffConflict();
          if (fromClose) source.revealSaveConflict?.();
          const canFocus = activePane.current && (activeElement === focus || activeElement === body);
          const opener = focus?.isConnected && focus !== body ? focus : el;
          setSaveConflict({ source, returnFocus: fromClose ? el : canFocus ? opener : null });
          update("dirty");
        } else {
          update("error", message);
        }
        return false;
      }).finally(() => {
        if (!confirmed && live() && editor.extension === "pptx" && snapshot.engine) {
          port.postMessage({ type: "saveCancelled", ...snapshot.engine });
        }
        writing = undefined;
        scheduleDraft();
      });
      writing = task;
      return task;
    }
    async function receive({ data }) {
      if (!live()) return;
      if (!opened) armOpeningWatchdog();
      try {
        if (data.type === "connected") {
          if (runtime) return;
          // QA diagnostic hook: simulate a sandbox that never finishes
          // loading (dead process / hung compile) to exercise the watchdog.
          try {
            if (view.localStorage.getItem("taomni.craftHangWasm") === "1") {
              view.localStorage.removeItem("taomni.craftHangWasm");
              await new Promise((resolve) => setTimeout(resolve, 180000));
              if (!live()) return;
            }
          } catch { /* storage unavailable: proceed without the diagnostic */ }
          runtime = acquireCraftRuntime(view, asset("./craft-editor.wasm"), source.craftRuntimeScope);
          const [wasm, file] = await Promise.all([runtime.bytes, source.read()]);
          if (!file.size || file.size > limit) throw new Error("Document size is outside the opening limit.");
          const original = await file.arrayBuffer();
          let bytes = original;
          if (converted) {
            try {
              bytes = (await editor.convert(new Uint8Array(original), source.extension, abort.signal, api)).slice().buffer;
            } catch (error) {
              const detail = {
                format: label("文件损坏或格式无效。", "The file is damaged or its format is invalid."),
                limits: label("文件超出转换限制。", "The file exceeds the conversion limits."),
                engine: label("转换器无法运行。", "The converter could not run."),
              }[error?.message];
              throw new Error([
                label("无法转换此文件。", "Could not convert this file."),
                detail ?? error?.message,
                label("请重试，或用原应用打开文件。", "Retry or open the file in its original application."),
              ].filter(Boolean).join(" "));
            }
          }
          const diskBytes = source.recovered && editor.needsCopy && source.readOriginal
            ? await (await source.readOriginal()).arrayBuffer() : bytes;
          if (writable && editor.needsCopy?.(new Uint8Array(diskBytes))) {
            requiresCopy = true;
            canSaveOriginal = false;
            if (live()) setCopyOnly(true);
          }
          const name = source.extension === editor.extension ? source.name : source.name.replace(/\.[^.]+$/, "." + editor.extension);
          const fontPlan = source.readSystemFont ? documentFonts(bytes, editor.extension) : { families: [], fallbacks: [], styles: [] };
          fontRequests = new Set([...fontPlan.families, ...fontPlan.fallbacks.flat()]
            .flatMap((family) => ["regular", ...fontPlan.styles].map((style) => `${style}:${family}`)));
          const transfers = [bytes];
          if (wasm instanceof ArrayBuffer) transfers.push(wasm);
          let toolbar;
          try { if (toolbarKey) toolbar = el.ownerDocument.defaultView?.localStorage.getItem(toolbarKey); } catch { /* unavailable */ }
          if (live()) port.postMessage({ type: "start", wasm, bytes, name, fontPlan, toolbar,
            languages: preferredLanguages.current, canOpen: Boolean(source.openDocument), canChoosePicture,
            canNew: Boolean(source.createDocument), displayName: converted ? source.name : undefined,
            canClose: Boolean(source.closeDocument), canSwitch: Boolean(source.switchDocument),
            documents: currentDocuments.current,
            canRestore: Boolean(drafts && source.openRecovery), canRecover: Boolean(drafts && source.openDrafts) }, transfers);
        } else if (data.type === "toolbar" && opened && activePane.current && toolbarKey
          && typeof data.state === "string" && data.state.length <= 16384) {
          try { el.ownerDocument.defaultView?.localStorage.setItem(toolbarKey, data.state); } catch { /* unavailable */ }
        } else if (data.type === "choosePicture" && opened && canChoosePicture && Number.isSafeInteger(data.id)) {
          const reply = (file) => port.postMessage({ type: "pictureChosen", id: data.id, file });
          if (choosingPicture || !activePane.current) return reply(null);
          choosingPicture = true;
          setOpenError("");
          try {
            const file = await source.choosePicture();
            if (live()) reply(activePane.current ? file : null);
          } catch (error) {
            if (live()) {
              reply(null);
              setOpenError(error.message ?? String(error));
            }
          } finally {
            choosingPicture = false;
          }
        } else if (data.type === "chooseDocument" && opened && source.openDocument) {
          setOpenError("");
          try { await source.openDocument(el); }
          catch (error) { if (live()) setOpenError(error.message ?? String(error)); }
        } else if (data.type === "newDocument" && opened && activePane.current) {
          if (data.template || !source.createDocument) {
            setOpenError(data.template
              ? label("暂不支持从模板或示例新建，请选择空白文档。", "Templates and samples are unavailable. Choose a blank document.")
              : label("请更新应用以新建文档。", "Update the application to create a document."));
            return;
          }
          setOpenError("");
          try { await source.createDocument(el); }
          catch (error) { if (live()) setOpenError(error.message ?? String(error)); }
        } else if (data.type === "closeDocument" && opened && activePane.current && source.closeDocument) {
          source.closeDocument(el, data.all === true);
        } else if (data.type === "switchDocument" && opened && activePane.current && source.switchDocument && typeof data.id === "string") {
          source.switchDocument(data.id);
        } else if (data.type === "recovery" && opened && activePane.current && drafts) {
          if (data.view === "versions") source.openRecovery?.();
          if (data.view === "drafts") source.openDrafts?.();
        } else if (data.type === "font" && fontRequests.delete(`${data.style}:${data.family}`)) {
          let bytes = null;
          if (live() && remainingFontBytes > 0) {
            const candidate = await source.readSystemFont(data.family, data.style).catch(() => null);
            if (candidate?.byteLength) {
              const payloadKey = fontPayloadKey(candidate);
              if (chargedFontPayloads.has(payloadKey)) {
                bytes = candidate;
              } else if (candidate.byteLength <= remainingFontBytes) {
                chargedFontPayloads.add(payloadKey);
                bytes = candidate;
                remainingFontBytes -= bytes.byteLength;
              }
            }
          }
          if (live()) port.postMessage({ type: "font", id: data.id, bytes }, bytes ? [bytes] : []);
        } else if (data.type === "scriptFallback" && source.readSystemFont && typeof data.script === "string"
          && !loadedFallbackScripts.has(data.script)) {
          const candidates = scriptFallbackFamilies(data.script);
          if (candidates.length) {
            loadedFallbackScripts.add(data.script);
            for (const family of candidates) {
              if (!live() || remainingFontBytes <= 0) break;
              const candidate = await source.readSystemFont(family, "regular").catch(() => null);
              if (candidate?.byteLength) {
                const payloadKey = fontPayloadKey(candidate);
                if (!chargedFontPayloads.has(payloadKey)) {
                  if (candidate.byteLength > remainingFontBytes) continue;
                  chargedFontPayloads.add(payloadKey);
                  remainingFontBytes -= candidate.byteLength;
                }
                if (live()) port.postMessage({ type: "scriptFallback", family, bytes: candidate }, [candidate]);
                break;
              }
            }
          }
        } else if (data.type === "model" && editor.extension === "pdf") {
          if (!["text-detection.onnx", "text-recognition.onnx"].includes(data.name)) return;
          const response = await fetch(asset("./" + data.name), { signal: abort.signal });
          const bytes = response.ok ? await response.arrayBuffer() : null;
          if (live()) port.postMessage({ type: "model", name: data.name, bytes }, bytes ? [bytes] : []);
        } else if (data.type === "opened") {
          opened = true;
          clearTimeout(openingTimer);
          if (recovered && writable) guard();
          update(recovered && writable ? "dirty" : "ready");
        } else if (data.type === "edited") {
          if (!writable) return;
          revision++;
          guard();
          update(writing ? "saving" : "dirty");
        } else if (data.type === "documentState") {
          if (!writable || !observeRevision(data)) return;
          if (data.dirty) {
            guard();
            scheduleDraft();
            update(writing ? "saving" : "dirty");
          } else clearCleanDraft();
        } else if (data.type === "draftBytes" || data.type === "draftUnavailable") {
          if (data.type === "draftBytes" && engineState?.docUid === data.docUid && data.epoch > engineState.epoch) {
            if (observeRevision({ ...data, dirty: true })) scheduleDraft();
          }
          drafts?.receive(data);
        } else if (data.type === "saveConfirmed") {
          if (confirmation?.id === data.id) confirmation.finish(data.clean === true);
        } else if (data.type === "exportDocument" && opened && activePane.current) {
          if (exporting) return;
          if (writing || request) {
            setExportError(label("请完成当前保存，然后重试导出。", "Finish the current save and retry the export."));
            return;
          }
          setExportError("");
          setCopiedExportError(null);
          exporting = writeCraftExport(source, data).catch((error) => {
            if (live()) setExportError(error.message ?? String(error));
          }).finally(() => { exporting = undefined; });
        } else if (data.type === "saveDocument") {
          if (data.saveId && data.saveId !== request?.id) return;
          if (writing) return;
          if (exporting) await exporting;
          if (!live()) return;
          if (!writable) throw new Error(zh ? "此文件为只读。" : "This file is read-only.");
          const target = craftSaveTarget(source, editor, request?.copy ? { ...data, saveAs: true } : data, requiresCopy);
          if (!(data.bytes instanceof ArrayBuffer) || !data.bytes.byteLength || data.bytes.byteLength > MAX_OFFICE_BYTES) {
            throw new Error("Invalid document bytes.");
          }
          const engine = observeRevision({ ...data, dirty: true }) ? { docUid: data.docUid, epoch: data.epoch } : undefined;
          if (revisioned && !engine) throw new Error("The editor save did not identify the current revision.");
          const continueEditing = converted && !closeSave && !(request?.copy ?? data.saveAs);
          pending = { target, continueEditing, edit: revision, revision: ++serial, requestId: crypto.randomUUID(), bytes: data.bytes, engine };
          if (request) clearTimeout(request.timer);
          settle(await write(pending, request?.focus ?? el));
          clearCleanDraft();
        } else if (data.type === "documentsSynced") {
          if (live() && (typeof data.version !== "number" || data.version >= documentsVersionRef.current)) {
            setDocumentsError("");
          }
        } else if (data.type === "documentsError") {
          if (live() && (typeof data.version !== "number" || data.version >= documentsVersionRef.current)) {
            setDocumentsError(data.message || label("文档列表同步失败，请重试。", "Failed to sync workspace documents. Retry."));
          }
        } else if (data.type === "error") {
          if (data.saveId && data.saveId !== request?.id) return;
          throw new Error(data.message);
        }
      } catch (error) {
        if (!live()) return;
        if (!opened) runtime?.release();
        settle(false);
        update(opened ? "error" : "failed", error.message ?? String(error));
      }
    }
    function connect(event) {
      if (port || event.source !== el.contentWindow || event.origin !== "null" || event.data !== "taoffice-craft-ready") return;
      if (event.ports.length === 1) {
        port = event.ports[0];
        port.onmessage = receive;
        return;
      }
      const channel = new MessageChannel();
      port = channel.port1;
      port.onmessage = receive;
      el.contentWindow.postMessage("taoffice-craft-connect", "*", [channel.port2]);
    }
    const sendDocuments = (value) => {
      const version = ++documentsVersionRef.current;
      port?.postMessage({ type: "documents", version, documents: value });
    };
    session.current = {
      openCopy,
      language: (value) => port?.postMessage({ type: "language", languages: value }),
      documents: sendDocuments,
      retryDocuments: () => {
        setDocumentsError("");
        sendDocuments(currentDocuments.current ?? []);
      },
      save,
      saveCopy: async (trigger) => (await save(true, trigger)) === true,
    };
    setSaveConflict(null);
    setCopyOnly(false);
    setDraftError("");
    setDocumentsError("");
    setExportError("");
    setCopiedExportError(null);
    function forwardEditCommand(event) {
      const command = event.detail?.command;
      if (!port || !opened || !activePane.current || el.ownerDocument.activeElement !== el
        || !["undo", "redo", "selectAll"].includes(command)) return;
      event.preventDefault();
      port.postMessage({ type: "editCommand", command });
    }
    update("opening");
    view.addEventListener("message", connect);
    view.addEventListener("taoffice:craft-edit-command", forwardEditCommand);
    el.src = asset("./craft-editor.sandbox.html");
    return () => {
      abort.abort();
      runtime?.release();
      clearTimeout(openingTimer);
      view.removeEventListener("message", connect);
      view.removeEventListener("taoffice:craft-edit-command", forwardEditCommand);
      try { port?.postMessage({ type: "disconnect" }); } catch { /* ignore */ }
      port?.close();
      settle(false);
      confirmation?.finish(false);
      drafts?.close();
      releaseDraft?.();
      conversionFocus.current = null;
      session.current = null;
    };
  }, [source, editor, converted, retry]);

  useEffect(() => { session.current?.language(languages); }, [languages]);
  useEffect(() => { session.current?.documents(workspaceDocuments ?? []); }, [workspaceDocuments]);

  const { phase, message } = status;
  const wasSavingConversion = useRef(false);
  useEffect(() => {
    if (phase === "saving") {
      if (conversionFocus.current) wasSavingConversion.current = true;
      return;
    }
    if (!wasSavingConversion.current) return;
    wasSavingConversion.current = false;
    const trigger = conversionFocus.current;
    conversionFocus.current = null;
    if (!trigger) return;
    const { ownerDocument } = trigger;
    const restore = () => {
      if (!activePane.current || !trigger.isConnected || trigger.disabled) return;
      const activeEl = ownerDocument.activeElement;
      if (!activeEl || activeEl === ownerDocument.body || activeEl === frame.current || activeEl === trigger) {
        trigger.focus({ preventScroll: true });
      }
    };
    restore();
    const raf = ownerDocument.defaultView?.requestAnimationFrame(restore);
    return () => { if (raf) ownerDocument.defaultView?.cancelAnimationFrame(raf); };
  }, [phase]);
  const conflict = saveConflict?.source === source ? saveConflict : null;
  const showConversion = converted && phase !== "opening" && phase !== "failed";
  return <section className="craft-document" data-testid="taoffice-craft" data-phase={phase} aria-label={editor.name}
    style={{ display: "flex", flexDirection: "column", width: "100%", height: "100%", minHeight: 0 }}>
    <WorkspaceFileSlot embedded />
    <div style={{ position: "relative", flex: 1, minHeight: 0, display: "flex" }}>
      <iframe key={retry} ref={frame} title={editor.name} sandbox="allow-scripts"
        style={{ width: "100%", height: "100%", border: 0 }} />
      {phase === "failed" && <div data-testid="taoffice-craft-failed" role="alert"
        style={{ position: "absolute", inset: 0, display: "flex", alignItems: "center", justifyContent: "center",
          background: "var(--taomni-bg)", color: "var(--taomni-text)", padding: 16, textAlign: "center" }}>
        <div style={{ display: "flex", flexDirection: "column", alignItems: "center", gap: 12, maxWidth: 440 }}>
          <p data-testid="taoffice-craft-status" role="alert" style={{ margin: 0 }}>
            {message || label("编辑器启动失败。", "The editor failed to start.")}</p>
          <p style={{ margin: 0, color: "var(--taomni-text-muted)" }}>
            {label("编辑器进程可能已退出。重试将重新启动编辑器，未保存的界面状态可能丢失。",
              "The editor process may have exited. Retry restarts the editor; unsaved in-memory state may be lost.")}</p>
          <Button data-testid="taoffice-craft-retry"
            onClick={() => restart((n) => n + 1)}>{zh ? "重试" : "Retry"}</Button>
        </div>
      </div>}
    </div>
    {copyOnly && phase !== "opening" && phase !== "failed" && <p data-testid="taoffice-craft-copy-only" role="status"
      className="px-2 py-1" style={{ color: "var(--taomni-warning-text)", background: "var(--taomni-warning-bg)" }}>
      {label("此工作簿包含可能在保存时变化的内容。保存将生成 XLSX 副本，保留原文件。",
        "This workbook contains content that may change on save. Save creates an XLSX copy and preserves the original file.")}
    </p>}
    {showConversion && <CraftConversionNotice sourceFormat={source.extension} format={editor.extension}
      sourceName={source.name} output={receipt?.source === source ? receipt.path : undefined}
      downloadOnly={source.downloadOnly} openCopy={source.openLastCopy && (() => session.current?.openCopy())}
      label={label} phase={phase} message={message} canSave={!source.readOnly && Boolean(source.trackDraft && source.saveCopy)}
      save={async (trigger) => {
        conversionFocus.current = trigger;
        await session.current?.saveCopy(trigger);
      }} />}
    {openError && <p role="alert">{openError}</p>}
    {documentsError && phase !== "failed" && <div className="fv-banner flex flex-wrap items-center gap-2"
      data-testid="taoffice-craft-documents-error"
      style={{ background: "var(--taomni-warning-bg)", color: "var(--taomni-warning-text)" }}>
      <span role="alert">{label("文档列表未能同步。", "Could not sync workspace document list.")} {documentsError}</span>
      <Button variant="ghost" data-testid="taoffice-craft-retry-documents" onClick={() => session.current?.retryDocuments()}>
        {zh ? "重试同步" : "Retry sync"}
      </Button>
      <Button variant="ghost" onClick={() => setDocumentsError("")}>{label("关闭提示", "Dismiss")}</Button>
    </div>}
    {exportError && <div className="fv-banner flex flex-wrap items-center gap-2"
      style={{ background: "var(--taomni-danger-bg)", color: "var(--taomni-danger-text)" }}>
      <span data-testid="taoffice-craft-export-error" role="alert">
        {label("无法导出 PDF。", "Could not export the PDF.")} {exportError}
      </span>
      <Button variant="ghost" data-testid="taoffice-craft-copy-export-error" onClick={async () => {
        try {
          await navigator.clipboard.writeText(exportError);
          setCopiedExportError({ error: exportError, success: true });
        } catch {
          setCopiedExportError({ error: exportError, success: false });
        }
      }}>{label("复制错误详情", "Copy error details")}</Button>
      <Button variant="ghost" data-testid="taoffice-craft-dismiss-export-error" onClick={() => {
        setExportError("");
        setCopiedExportError(null);
        frame.current?.focus({ preventScroll: true });
      }}>{label("关闭提示", "Dismiss")}</Button>
      {copiedExportError?.error === exportError && <span role="status">{copiedExportError.success
        ? label("已复制错误详情。", "Error details copied.")
        : label("无法访问剪贴板。可以选中错误详情复制。", "Clipboard unavailable. Select the error details to copy them.")}</span>}
    </div>}
    {draftError && <p className="px-2 py-1 text-ui-danger" data-testid="taoffice-craft-draft-status" role="status">
      {label("未能自动保留草稿。", "Could not keep the recovery draft automatically.")} {draftError}
    </p>}
    {conflict && (active && conflict.returnFocus
      ? <DocumentSaveConflict label={label} source={source} returnFocus={conflict.returnFocus}
          saveCopy={() => session.current?.saveCopy() ?? false} saveError={phase === "error" ? message : ""}
          onDismiss={() => {
            setSaveConflict(null);
            setStatus({ phase: "dirty" });
          }} />
      : <Button data-testid="taoffice-craft-resolve-conflict"
          onClick={() => setSaveConflict({ source, returnFocus: frame.current })}>
          {label("处理保存冲突…", "Resolve save conflict…")}
        </Button>)}
    {!conflict && !showConversion && ["opening", "error"].includes(phase) && <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
      {phase === "error" && <Button onClick={() => { void session.current?.save(); }}>{zh ? "重试保存" : "Retry save"}</Button>}
      {phase === "error" && source.saveCopy && <Button data-testid="taoffice-craft-copy"
        onClick={() => { void session.current?.saveCopy(); }}>{zh ? "保存副本…" : "Save a copy…"}</Button>}
      <span data-testid="taoffice-craft-status" role={phase === "error" ? "alert" : "status"}>
        {message || ({ opening: zh ? "正在打开…" : "Opening…", dirty: zh ? "有未保存的更改" : "Unsaved changes",
          saving: zh ? "正在保存…" : "Saving…" })[phase]}</span>
    </div>}
  </section>;
}
