import { MAX_OFFICE_BYTES } from "../../../crates/taomni-plugin-api/frontend/taofficeLimits.ts";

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
      showFrame(entry.activeInFrame && !["failed", "error"].includes(phase));
    }
  }
  function changed(entry) {
    if (entry.source.readOnly || entry.release || !entry.source.trackDraft) return;
    entry.release = entry.source.trackDraft({ saveMode: "copy", save: () => save(entry), discard: () => {} });
  }
  async function save(entry) {
    if (entry.doc === undefined || !records.has(entry.key) || entry.source.readOnly) return false;
    if (entry.saving) return entry.saving;
    if (entry.snapshot) return write(entry, entry.snapshot);
    if (!entry.requested) {
      entry.lastWrite = null;
      entry.requested = send({ type: "save", key: entry.key, doc: entry.doc }).then(() => entry.lastWrite ?? false)
        .catch((error) => { status(entry, "error", String(error.message ?? error)); return false; })
        .finally(() => { entry.requested = null; });
    }
    return entry.requested;
  }
  function write(entry, bytes) {
    if (entry.saving) return entry.saving;
    changed(entry);
    const revision = entry.revision;
    status(entry, "saving");
    entry.saving = Promise.resolve().then(() => entry.source.saveCopy(new Uint8Array(bytes))).then((path) => {
      if (!records.has(entry.key)) return false;
      if (!path || revision !== entry.revision) {
        status(entry, "dirty");
        return false;
      }
      entry.release?.();
      entry.release = null;
      entry.snapshot = null;
      status(entry, "saved");
      return true;
    }).catch((error) => { status(entry, "error", String(error.message ?? error)); return false; })
      .finally(() => { entry.saving = null; });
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
    } else if (data.type === "states") {
      for (const { key, dirty, revision } of data.docs) {
        const entry = records.get(key);
        if (!entry || (entry.generation === revision && entry.engineDirty === dirty)) continue;
        entry.generation = revision;
        entry.engineDirty = dirty;
        if (dirty && !entry.source.readOnly) {
          entry.revision++;
          entry.snapshot = null;
          changed(entry);
          status(entry, "dirty");
        }
      }
    } else if (data.type === "savedBytes") {
      const entry = records.get(data.key);
      if (!entry) return;
      if (entry.source.readOnly) {
        status(entry, "readonly");
      } else if (data.bytes instanceof ArrayBuffer && data.bytes.byteLength && data.bytes.byteLength <= MAX_OFFICE_BYTES) {
        entry.snapshot = data.bytes;
        entry.lastWrite = write(entry, data.bytes);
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
      const entry = { key: crypto.randomUUID(), source, notify, phase: "opening", revision: 0 };
      records.set(entry.key, entry);
      const open = started.then(async () => {
        if (!records.has(entry.key)) return;
        const file = await source.read();
        if (!file.size || file.size > (source.maxOpenBytes ?? MAX_OFFICE_BYTES)) throw Error("Document exceeds the opening limit.");
        const bytes = await file.arrayBuffer();
        if (!records.has(entry.key)) return;
        if (selected) { selected.activeInFrame = false; showFrame(false); }
        entry.doc = await send({ type: "open", key: entry.key, name: source.name, bytes }, [bytes]);
        if (!records.has(entry.key)) {
          await send({ type: "close", key: entry.key, doc: entry.doc });
          return;
        }
        status(entry, "ready");

      }).catch((error) => status(entry, "failed", String(error.message ?? error))).finally(() => {
        if (selected && selected !== entry && selected.doc !== undefined) return activate(selected);
      });
      function activate(target) {
        return send({ type: "activate", key: target.key, doc: target.doc }).then(() => {
          if (selected !== target) return;
          target.activeInFrame = true;
          status(target, target.phase);
        }).catch((error) => status(target, "error", String(error)));
      }
      return {
        language(preferences) {
          if (preferences === languages) return;
          languages = preferences;
          void started.then(() => {
            if (!signal.aborted && preferences === languages) return send({ type: "language", languages });
          }).catch((error) => status(entry, "error", String(error.message ?? error)));
        },
        select(active) {
          if (!active) {
            if (selected === entry) { selected = null; showFrame(false); }
            return;
          }
          selected = entry;
          entry.activeInFrame = false;
          showFrame(false);
          wrapper.dataset.phase = "opening";
          void open.then(() => { if (selected === entry && entry.doc !== undefined) return activate(entry); });
        },
        retrySave: () => save(entry),
        close() {
          records.delete(entry.key);
          entry.release?.();
          if (entry === selected) { selected = null; showFrame(false); }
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
