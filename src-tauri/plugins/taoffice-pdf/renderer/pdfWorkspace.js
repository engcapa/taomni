import { MAX_OFFICE_BYTES } from "../../../crates/taomni-plugin-api/frontend/taofficeLimits.ts";
import { createDocumentCheckpoint } from "../../../crates/taomni-plugin-api/frontend/documentCheckpoint.js";

const asset = (name) => new URL(name, import.meta.url).href;
// Each tab imports its own signed renderer URL. The workspace DOM node owns
// the shared instance so a detached window gets its own editor.
const owner = Symbol.for("taomni.taoffice-pdf.workspace.v1");

export function pdfWorkspace(surface) {
  return surface[owner] ??= createWorkspace(surface);
}

function createWorkspace(surface) {
  const doc = surface.ownerDocument;
  const view = doc.defaultView;
  const wrapper = doc.createElement("section");
  wrapper.dataset.testid = "taoffice-craft";
  Object.assign(wrapper.style, { width: "100%", height: "100%", pointerEvents: "auto" });
  const frame = doc.createElement("iframe");
  frame.title = "PdfCraft";
  frame.setAttribute("sandbox", "allow-scripts");
  Object.assign(frame.style, { display: "block", width: "100%", height: "100%", border: "0" });
  wrapper.append(frame);
  surface.append(wrapper);
  const controller = new AbortController();
  const { signal } = controller;
  const records = new Map();
  const requests = new Map();
  let port, selected, languages, next = 0;
  let selectionVersion = 0;
  let opening = 0;
  let accept, reject;
  const started = new Promise((resolve, fail) => { accept = resolve; reject = fail; });
  const timeout = setTimeout(() => reject(Error("PDF editor startup timed out.")), 60000);
  function send(data, transfers = []) {
    signal.throwIfAborted();
    const request = ++next;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        requests.delete(request);
        reject(Error("The PDF editor did not answer."));
      }, 55000);
      requests.set(request, { resolve, reject, timer });
      port.postMessage({ ...data, request }, transfers);
    });
  }
  // Keep the canvas sized while it starts or changes document. A display:none
  // ancestor can suspend the WebView animation loop that processes requests.
  function showFrame(visible) {
    wrapper.style.opacity = visible ? "1" : "0";
    wrapper.style.pointerEvents = visible ? "auto" : "none";
    wrapper.inert = !visible;
  }
  showFrame(false);
  function status(entry, phase, message = "") {
    if (!records.has(entry.key)) return;
    entry.phase = phase;
    entry.notify({ phase, message });
    if (selected === entry) {
      wrapper.dataset.phase = !entry.activeInFrame && phase === "ready" ? "opening" : phase;
      showFrame(entry.activeInFrame && phase !== "failed");
    }
  }
  function invalidateSelection() {
    selectionVersion++;
    if (selected) {
      selected.activeInFrame = false;
      wrapper.dataset.phase = selected.phase === "failed" ? "failed" : "opening";
    }
    showFrame(false);
  }
  function activateSelected() {
    const target = selected;
    if (opening || !target || target.doc === undefined) return;
    const version = selectionVersion;
    const current = () => version === selectionVersion && selected === target;
    void send({ type: "activate", key: target.key, doc: target.doc, canOpen: Boolean(target.source.openDocument) }).then(() => {
      if (!current()) return;
      target.activeInFrame = true;
      status(target, target.phase);
    }).catch((error) => {
      if (current()) status(target, "error", String(error.message ?? error));
    });
  }
  function changed(entry) {
    if (entry.source.readOnly || entry.release || !entry.source.trackDraft) return;
    entry.release = entry.source.trackDraft({
      saveMode: "copy",
      save: () => save(entry),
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
    clearTimeout(entry.draftTimer);
    if (!entry.checkpoint || !entry.release || !entry.engineDirty || entry.saving) return;
    const generation = entry.generation;
    entry.draftTimer = setTimeout(() => {
      void persist(entry).then(() => reportDraft(entry, "")).catch((error) => {
        if (generation === entry.generation) reportDraft(entry, error.message ?? String(error));
      });
    }, 1500);
  }
  async function keep(entry) {
    if (entry.saving) await entry.saving;
    clearTimeout(entry.draftTimer);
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
    clearTimeout(entry.draftTimer);
    return entry.checkpoint?.discard({ discover: true, current });
  }
  function reconcileClean(entry) {
    if (entry.engineDirty !== false || entry.saving || entry.requested || !entry.release || entry.recovered) return;
    const generation = entry.generation;
    const current = () => records.has(entry.key) && generation === entry.generation && !entry.engineDirty && !entry.saving;
    void Promise.resolve(discard(entry, current)).then(() => {
      if (!current()) return;
      entry.release?.();
      entry.release = null;
      entry.snapshot = null;
      reportDraft(entry, "");
      status(entry, "ready");
    }).catch((error) => { if (current()) reportDraft(entry, error.message ?? String(error)); });
  }
  async function save(entry) {
    if (entry.doc === undefined || !records.has(entry.key) || entry.source.readOnly) return false;
    if (entry.saving) return entry.saving;
    if (entry.snapshot) return write(entry, entry.snapshot);
    if (!entry.requested) {
      entry.lastWrite = null;
      entry.requested = send({ type: "save", key: entry.key, doc: entry.doc }).then(() => entry.lastWrite ?? false)
        .catch((error) => { status(entry, "error", String(error.message ?? error)); return false; })
        .finally(() => { entry.requested = null; reconcileClean(entry); });
    }
    return entry.requested;
  }
  function write(entry, snapshot) {
    if (entry.saving) return entry.saving;
    status(entry, "saving");
    clearTimeout(entry.draftTimer);
    entry.saving = Promise.resolve(entry.checkpoint?.flush())
      .then(() => records.has(entry.key) && entry.source.saveCopy(new Uint8Array(snapshot.bytes))).then(async (path) => {
      if (!records.has(entry.key)) return false;
      if (!path || entry.generation > snapshot.generation) {
        status(entry, entry.release ? "dirty" : "ready");
        return false;
      }
      const clean = await send({ type: "saveAck", key: entry.key, doc: entry.doc, revision: snapshot.generation });
      if (!records.has(entry.key)) return false;
      const savedRevision = () => records.has(entry.key) && !(entry.engineDirty && entry.generation > snapshot.generation);
      if (!clean || !savedRevision()) {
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
      status(entry, "saved");
      return true;
    }).catch((error) => { status(entry, "error", String(error.message ?? error)); return false; })
      .finally(() => { entry.saving = null; reconcileClean(entry); scheduleDraft(entry); });
    return entry.saving;
  }
  async function receive({ data }) {
    if (signal.aborted) return;
    if (data.type === "reply") {
      const request = requests.get(data.request);
      if (request) {
        clearTimeout(request.timer);
        requests.delete(data.request);
        if (data.message) request.reject(Error(data.message));
        else request.resolve(data.doc);
      }
    } else if (data.type === "connected") {
      try {
        const response = await fetch(asset("./craft-editor.wasm"), { signal });
        if (!response.ok) throw Error("Could not read the signed PDF runtime.");
        const wasm = await response.arrayBuffer();
        await send({ type: "start", wasm }, [wasm]);
        clearTimeout(timeout);
        accept();
      } catch (error) { reject(error); }
    } else if (data.type === "chooseDocument") {
      const target = selected;
      if (!target?.activeInFrame || !target.source.openDocument) return;
      target.notify({ openError: "" });
      try { await target.source.openDocument(frame); }
      catch (error) {
        if (records.has(target.key)) target.notify({ openError: String(error.message ?? error) });
      }
    } else if (data.type === "states") {
      for (const { key, dirty, revision } of data.docs) {
        const entry = records.get(key);
        if (!entry || revision < entry.generation || entry.generation === revision && entry.engineDirty === dirty) continue;
        entry.generation = revision;
        entry.engineDirty = dirty;
        if (entry.snapshot?.generation < revision) entry.snapshot = null;
        if (dirty && !entry.source.readOnly) {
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
        entry.snapshot = { bytes: data.bytes, generation: data.revision };
        entry.lastWrite = write(entry, entry.snapshot);
      } else {
        status(entry, "error", "Invalid PDF save data.");
      }
    } else if (data.type === "model" && ["text-detection.onnx", "text-recognition.onnx"].includes(data.name)) {
      const response = await fetch(asset("./" + data.name), { signal }).catch(() => null);
      const bytes = response?.ok ? await response.arrayBuffer() : null;
      if (!signal.aborted) port.postMessage({ type: "model", name: data.name, bytes }, bytes ? [bytes] : []);
    } else if (data.type === "failure") {
      reject(Error(data.message));
      if (selected) status(selected, "error", data.message);
    }
  }
  function connect(event) {
    if (port || event.origin !== "null" || event.source !== frame.contentWindow || event.data !== "taoffice-craft-ready") return;
    const channel = new MessageChannel();
    port = channel.port1;
    port.onmessage = receive;
    frame.contentWindow.postMessage("taoffice-craft-connect", "*", [channel.port2]);
  }
  view.addEventListener("message", connect, { signal });
  frame.src = asset("./craft-editor.sandbox.html") + "#workspace";

  return {
    attach(source, notify) {
      const entry = {
        key: crypto.randomUUID(), source, notify, phase: "opening", generation: -1,
        recovered: Boolean(source.recovered), draftRevision: source.recovered?.revision ?? 0,
        checkpoint: source.drafts && createDocumentCheckpoint({ lease: source.drafts, recovered: source.recovered }),
      };
      records.set(entry.key, entry);
      const read = Promise.resolve().then(async () => {
        if (signal.aborted || !records.has(entry.key)) return;
        const file = await source.read();
        if (!file.size || file.size > (source.maxOpenBytes ?? MAX_OFFICE_BYTES)) throw Error("Document exceeds the opening limit.");
        return file.arrayBuffer();
      });
      void Promise.all([started, read]).then(async ([, bytes]) => {
        if (!records.has(entry.key)) return;
        // PdfCraft activates a document when it opens it. Wait for pending
        // opens before showing the document selected by the workspace tabs.
        opening++;
        invalidateSelection();
        try {
          entry.doc = await send({ type: "open", key: entry.key, name: source.name, bytes }, [bytes]);
          if (!records.has(entry.key)) {
            await send({ type: "close", key: entry.key, doc: entry.doc });
          } else {
            if (entry.recovered) changed(entry);
            status(entry, entry.recovered ? "dirty" : "ready");
          }
        } finally {
          opening--;
          activateSelected();
        }
      }).catch((error) => status(entry, "failed", String(error.message ?? error)));
      return {
        language(preferences) {
          if (preferences === languages) return;
          languages = preferences;
          void started.then(() => {
            if (!signal.aborted && preferences === languages) return send({ type: "language", languages });
          }).catch((error) => status(entry, "error", String(error.message ?? error)));
        },
        select(active) {
          if (Boolean(active) === (selected === entry)) return;
          selected = active ? entry : null;
          invalidateSelection();
          activateSelected();
        },
        retrySave: () => save(entry),
        close() {
          records.delete(entry.key);
          clearTimeout(entry.draftTimer);
          entry.checkpoint?.close();
          entry.release?.();
          if (entry === selected) {
            selected = null;
            invalidateSelection();
          }
          if (records.size) {
            if (entry.doc !== undefined) void send({ type: "close", key: entry.key, doc: entry.doc }).catch(() => {});
            return;
          }
          clearTimeout(timeout);
          controller.abort();
          reject(signal.reason);
          for (const request of requests.values()) { clearTimeout(request.timer); request.reject(signal.reason); }
          requests.clear();
          port?.close();
          wrapper.remove();
          delete surface[owner];
        },
      };
    },
  };
}
