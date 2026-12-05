// Dedicated channel for a PDF workspace. Native DocId is stable across tab reordering.
export function connectPdfWorkspace(init) {
  const canvas = document.querySelector("canvas[data-host=page]");
  canvas.dataset.sharedTabs = "";
  function connect(event) {
    if (event.source !== parent || event.data !== "taoffice-craft-connect" || event.ports.length !== 1) return;
    window.removeEventListener("message", connect);
    const port = event.ports[0];
    const enableDocumentOpen = connectCraftDocumentOpen(port);
    const api = () => window.pdfcraft;
    const delay = (ms) => new Promise((done) => setTimeout(done, ms));
    let ready, queue = Promise.resolve();
    const started = new Promise((done) => { ready = done; });
    const ids = new Map();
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
    canvas.addEventListener("pdfcraft:failed", (event) => port.postMessage({ type: "failure", message: event.detail.error }));
    window.addEventListener("keydown", (event) => {
      if (event.isComposing || event.altKey || !(event.metaKey || event.ctrlKey) || !event.shiftKey || event.key.toLowerCase() !== "s") return;
      event.preventDefault();
      event.stopImmediatePropagation();
      if (!event.repeat) api().execute("file.save", {}).catch((error) => port.postMessage({ type: "failure", message: String(error) }));
    }, true);
    canvas.addEventListener("pdfcraft:save", ({ detail }) => {
      const doc = Number(detail.id);
      const key = ids.get(doc);
      if (key) port.postMessage({ type: "savedBytes", key, bytes: detail.bytes }, [detail.bytes]);
    });
    // PdfCraft emits one aggregate dirty transition. Inspect each document on
    // edits too, so edits in a second tab acquire their own close guard.
    let checking = false;
    let lastState = "";
    async function inspect() {
      if (checking || !ids.size) return;
      checking = true;
      try {
        const { documents } = await api().docInspect();
        const docs = documents.map(({ doc, dirty, revision }) => ({ key: ids.get(doc), dirty, revision })).filter((row) => row.key);
        const state = JSON.stringify(docs);
        if (state !== lastState) {
          lastState = state;
          port.postMessage({ type: "states", docs });
        }
      } finally { checking = false; }
    }
    const changed = () => { setTimeout(() => inspect().catch(() => {}), 30); };
    canvas.addEventListener("pdfcraft:dirty", changed);
    window.addEventListener("keyup", changed, true);
    window.addEventListener("pointerup", changed, true);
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
      const command = (name, doc) => api().request("taoffice." + name, { doc });
      if (data.type === "open") {
        const before = new Set((await api().docInspect()).documents.map(({ doc }) => doc));
        canvas.dispatchEvent(new CustomEvent("pdfcraft:open", { detail: { name: data.name, bytes: data.bytes } }));
        const deadline = performance.now() + 45000;
        do {
          const { documents } = await api().docInspect();
          const added = documents.find((entry) => !before.has(entry.doc) && entry.name === data.name);
          if (added) {
            ids.set(added.doc, data.key);
            return added.doc;
          }
          await delay(100);
        } while (performance.now() < deadline);
        throw new Error("Could not open " + data.name);
      }
      if (ids.get(data.doc) !== data.key) throw new Error("This PDF is closed.");
      if (data.type === "close") {
        await command("close", data.doc);
        ids.delete(data.doc);
      } else if (data.type === "activate" || data.type === "save") {
        await command(data.type, data.doc);
        if (data.type === "activate") enableDocumentOpen(data.canOpen);
      }
    }
    port.onmessage = ({ data }) => {
      if (data.type === "model") {
        models.get(data.name)?.resolve(data.bytes);
        models.delete(data.name);
        return;
      }
      queue = queue.then(() => perform(data)).then(
        (doc) => port.postMessage({ type: "reply", request: data.request, doc }),
        (error) => port.postMessage({ type: "reply", request: data.request, message: String(error.message ?? error) }),
      );
    };
    port.postMessage({ type: "connected" });
  }
  window.addEventListener("message", connect);
  parent.postMessage("taoffice-craft-ready", "*");
}
