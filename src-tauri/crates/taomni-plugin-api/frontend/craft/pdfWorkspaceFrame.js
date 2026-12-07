// Dedicated channel for a PDF workspace. Native DocId is stable across tab reordering.
export function connectPdfWorkspace(init, openWorkspacePdf) {
  const canvas = document.querySelector("canvas[data-host=page]");
  canvas.dataset.sharedTabs = "";
  function connect(event) {
    if (event.source !== parent || event.data !== "taoffice-craft-connect" || event.ports.length !== 1) return;
    window.removeEventListener("message", connect);
    const port = event.ports[0];
    const enableDocumentOpen = connectCraftDocumentOpen(port);
    const api = () => window.pdfcraft;
    let ready, activeKey, queue = Promise.resolve();
    const started = new Promise((done) => { ready = done; });
    window.addEventListener("focus", () => {
      if (document.activeElement === document.body) canvas.focus({ preventScroll: true });
    });
    const ids = new Map();
    const locked = new Map();
    const models = new Map();
    const fetch = window.fetch.bind(window);
    window.fetch = (input, options) => {
      const name = typeof input === "string" && /^models\/(text-detection\.onnx|text-recognition\.onnx)$/.exec(input)?.[1];
      if (!name) return fetch(input, options);
      if (!models.has(name)) {
        let resolve;
        const bytes = new Promise((done) => { resolve = done; });
        models.set(name, { bytes, resolve });
        port.postMessage({ type: "model", name });
      }
      return models.get(name).bytes.then((bytes) => new Response(bytes, { status: bytes ? 200 : 404 }));
    };
    canvas.addEventListener("pdfcraft:ready", () => ready());
    canvas.addEventListener("pdfcraft:failed", (event) => port.postMessage({ type: "startupFailure", message: event.detail.error }));
    window.addEventListener("keydown", (event) => {
      if (event.isComposing || event.altKey || !(event.metaKey || event.ctrlKey) || !event.shiftKey || event.key.toLowerCase() !== "s") return;
      event.preventDefault();
      event.stopImmediatePropagation();
      const key = activeKey;
      if (!event.repeat && key) api().execute("file.save_as", {}).catch((error) => {
        port.postMessage({ type: "saveFailure", key, message: String(error) });
      });
    }, true);
    canvas.addEventListener("pdfcraft:save", ({ detail }) => {
      const [doc, revision] = String(detail.id).split(":").map(Number);
      const key = ids.get(doc);
      if (key && Number.isSafeInteger(revision)) {
        port.postMessage({ type: "savedBytes", key, revision, copy: detail.saveAs === true, bytes: detail.bytes }, [detail.bytes]);
      }
    });
    canvas.addEventListener("pdfcraft:document-states", ({ detail }) => {
      const docs = JSON.parse(detail).map(([doc, revision, dirty]) => ({ key: ids.get(doc), dirty, revision }))
        .filter((row) => row.key);
      if (docs.length) port.postMessage({ type: "states", docs });
    });
    function open(key, { name, bytes }, password) {
      const doc = openWorkspacePdf(name, new Uint8Array(bytes), password);
      if (doc === undefined) {
        locked.set(key, { name, bytes });
        return null;
      }
      ids.set(doc, key);
      activeKey = key;
      return doc;
    }
    async function perform(data) {
      if (data.type === "start") {
        await init({ module_or_path: data.wasm });
        await started;
        return;
      }
      if (data.type === "language") {
        await applyCraftLanguage("pdfcraft", api(), data.languages);
        return;
      }
      if (data.type === "documents") {
        await api().request("taoffice.workspaceDocuments", {
          documents: Array.isArray(data.documents) ? data.documents : [],
          canClose: data.canClose === true,
          canSwitch: data.canSwitch === true,
        });
        return;
      }
      const command = (name, doc, options) => api().request("taoffice." + name, { doc, ...options });
      if (data.type === "open") return open(data.key, data);
      if (data.type === "unlock") {
        const file = locked.get(data.key);
        if (!file) throw new Error("This password request is closed.");
        locked.delete(data.key);
        return open(data.key, file, data.password);
      }
      if (data.type === "cancelOpen") {
        locked.delete(data.key);
        return;
      }
      if (ids.get(data.doc) !== data.key) throw new Error("This PDF is closed.");
      if (data.type === "close") {
        await command("close", data.doc);
        ids.delete(data.doc);
        if (activeKey === data.key) activeKey = undefined;
      } else if (data.type === "saveAck") {
        const confirmed = await api().request("taoffice.confirmSave", { doc: data.doc, revision: data.revision });
        return confirmed?.clean === true;
      } else if (data.type === "draftSnapshot") {
        let bytes;
        const capture = ({ detail }) => { if (detail.request === data.request) bytes = detail.bytes; };
        canvas.addEventListener("pdfcraft:draft-snapshot", capture);
        try {
          await api().request("taoffice.draftSnapshot", { doc: data.doc, revision: data.revision, request: data.request });
          if (!(bytes instanceof ArrayBuffer)) throw new Error("The editor did not return a PDF draft.");
          return bytes;
        } finally {
          canvas.removeEventListener("pdfcraft:draft-snapshot", capture);
        }
      } else if (data.type === "activate" || data.type === "save") {
        await command(data.type, data.doc, data.type === "save" ? { copy: data.copy === true } : undefined);
        if (data.type === "activate") {
          activeKey = data.key;
          enableDocumentOpen({ open: data.canOpen, close: data.canClose, switch: data.canSwitch });
          await api().request("taoffice.workspaceDocuments", {
            documents: Array.isArray(data.documents) ? data.documents : [],
            canClose: data.canClose === true,
            canSwitch: data.canSwitch === true,
          });
        }
      }
    }
    port.onmessage = ({ data }) => {
      if (data.type === "model") {
        models.get(data.name)?.resolve(data.bytes);
        models.delete(data.name);
        return;
      }
      queue = queue.then(() => perform(data)).then(
        (doc) => port.postMessage({ type: "reply", request: data.request, doc }, doc instanceof ArrayBuffer ? [doc] : []),
        (error) => port.postMessage({ type: "reply", request: data.request, message: String(error.message ?? error) }),
      );
    };
    port.postMessage({ type: "connected" });
  }
  window.addEventListener("message", connect);
  parent.postMessage("taoffice-craft-ready", "*");
}
