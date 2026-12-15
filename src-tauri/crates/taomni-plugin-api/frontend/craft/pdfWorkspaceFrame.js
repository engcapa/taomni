// Dedicated channel for a PDF workspace. Native DocId is stable across tab reordering.
export function connectPdfWorkspace(init, openWorkspacePdf, fonts = null) {
  const canvas = document.querySelector("canvas[data-host=page]");
  canvas.dataset.sharedTabs = "";
  const PDF_ORDERING_FALLBACKS = {
    GB1: ["SimSun", "Microsoft YaHei", "Songti SC", "PingFang SC", "Noto Serif CJK SC", "Noto Sans CJK SC", "WenQuanYi Zen Hei"],
    CNS1: ["SimSun", "Microsoft YaHei", "Songti SC", "PingFang SC", "Noto Serif CJK SC", "Noto Sans CJK SC", "WenQuanYi Zen Hei"],
    Japan1: ["Yu Mincho", "MS Mincho", "Hiragino Mincho ProN", "Hiragino Sans", "Noto Serif CJK JP", "Noto Sans CJK JP"],
    Korea1: ["Malgun Gothic", "Batang", "Apple SD Gothic Neo", "Noto Serif CJK KR", "Noto Sans CJK KR"],
  };
  function connect(port) {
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
    const fontRequests = new Map();
    let fontRequestId = 0;
    let addedFontCount = 0;
    async function loadFont(family, style) {
      if (!fonts) return false;
      if (fonts.hasDocumentFont(family, fontStyleNames[style])) return true;
      const bytes = await new Promise((resolve) => {
        const id = ++fontRequestId;
        fontRequests.set(id, resolve);
        port.postMessage({ type: "font", id, family, style });
      });
      if (!bytes) return false;
      const added = Boolean(fonts.addDocumentFont(family, new Uint8Array(bytes)));
      if (added) {
        addedFontCount++;
        performance.mark("taoffice-document-font", { detail: { family, style } });
      }
      return added;
    }
    async function ensureDocumentFonts(doc) {
      if (!fonts || doc === null || doc === undefined) return;
      const report = await api().request("taoffice.fontReport", { doc }).catch(() => null);
      if (!report || !Array.isArray(report.fonts)) return;
      const families = [];
      const fallbackGroups = [];
      const seenOrderings = new Set();
      let bold = false;
      let italic = false;
      for (const font of report.fonts) {
        if (font.embedded || font.hostResolved) continue;
        const raw = String(font.name ?? "").replace(/^[A-Z]{6}\+/, "").trim();
        if (raw && !font.substitute) {
          if (/bold/i.test(raw)) bold = true;
          if (/italic|oblique/i.test(raw)) italic = true;
          const base = raw.replace(/[-,](?:BoldItalic|BoldOblique|Bold|Italic|Oblique|Regular|Roman|Medium|Light|PSMT|MT|PS)$/i, "").trim();
          if (base && !families.includes(base)) families.push(base);
        }
        if (font.ordering && PDF_ORDERING_FALLBACKS[font.ordering] && !seenOrderings.has(font.ordering)) {
          seenOrderings.add(font.ordering);
          fallbackGroups.push(PDF_ORDERING_FALLBACKS[font.ordering]);
        }
      }
      if (!families.length && !fallbackGroups.length) return;
      const styles = [];
      if (bold) styles.push("bold");
      if (italic) styles.push("italic");
      if (bold && italic) styles.push("boldItalic");
      const before = addedFontCount;
      await loadCraftFonts({ families, fallbacks: fallbackGroups, styles }, loadFont);
      if (addedFontCount > before) {
        await api().request("taoffice.fontsUpdated", {}).catch(() => {});
      }
    }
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
    canvas.addEventListener("pdfcraft:export-part", ({ detail }) => {
      if (!detail || !(detail.bytes instanceof ArrayBuffer)) return;
      const doc = Number(detail.doc);
      const revision = Number(detail.revision);
      const index = Number(detail.index);
      const count = Number(detail.count);
      const key = ids.get(doc);
      if (
        !key
        || typeof detail.batchId !== "string"
        || !detail.batchId
        || !Number.isSafeInteger(doc)
        || !Number.isSafeInteger(revision)
        || !Number.isSafeInteger(index)
        || !Number.isSafeInteger(count)
        || index < 0
        || count < 1
        || index >= count
      ) {
        return;
      }
      port.postMessage(
        {
          type: "exportPdf",
          batchId: detail.batchId,
          key,
          doc,
          revision,
          index,
          count,
          name: detail.name,
          deleteAfter: detail.deleteAfter === true,
          bytes: detail.bytes,
        },
        [detail.bytes],
      );
    });
    canvas.addEventListener("pdfcraft:save", ({ detail }) => {
      // Legacy web file service export without batch metadata (never implies page deletion).
      if (detail.id == null && detail.saveAs === true && activeKey && detail.bytes instanceof ArrayBuffer) {
        port.postMessage({ type: "exportPdf", key: activeKey, name: detail.name, bytes: detail.bytes, legacy: true }, [detail.bytes]);
        return;
      }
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
    async function open(key, { name, bytes, fontPlan }, password) {
      if (fonts && fontPlan && (fontPlan.families?.length || fontPlan.fallbacks?.length)) {
        await loadCraftFonts(fontPlan, loadFont);
      }
      const doc = openWorkspacePdf(name, new Uint8Array(bytes), password);
      if (doc === undefined) {
        locked.set(key, { name, bytes });
        return null;
      }
      ids.set(doc, key);
      activeKey = key;
      await ensureDocumentFonts(doc);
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
      } else if (data.type === "confirmExportDelete") {
        const confirmed = await api().request("taoffice.confirmExportDelete", {
          doc: data.doc,
          revision: data.revision,
          batchId: data.batchId,
        });
        return confirmed?.deleted === true;
      } else if (data.type === "cancelExportBatch") {
        await api().request("taoffice.cancelExportBatch", { batchId: data.batchId }).catch(() => {});
        return true;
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
      if (data.type === "editCommand") {
        dispatchCraftEditCommand(canvas, data.command);
        return;
      }
      if (data.type === "font" && fontRequests.has(data.id)) {
        fontRequests.get(data.id)(data.bytes);
        fontRequests.delete(data.id);
        return;
      }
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
  if (parent.opener) {
    offerCraftPort(connect);
    return;
  }
  const accept = (event) => {
    if (event.source !== parent || event.data !== "taoffice-craft-connect" || event.ports.length !== 1) return;
    window.removeEventListener("message", accept);
    connect(event.ports[0]);
  };
  window.addEventListener("message", accept);
  parent.postMessage("taoffice-craft-ready", "*");
}
