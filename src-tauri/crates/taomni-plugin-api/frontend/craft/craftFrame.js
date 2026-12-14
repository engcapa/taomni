async function loadFontsConcurrently(items, load) {
  let next = 0;
  async function worker() {
    while (next < items.length) await load(items[next++]);
  }
  await Promise.all(Array.from({ length: Math.min(4, items.length) }, worker));
}

export async function loadCraftFonts({ families, fallbacks, styles = [] }, loadFamily) {
  const groups = [...families.map((family) => [family]), ...fallbacks];
  const loads = new Map();
  const available = new Set();
  await loadFontsConcurrently(groups, async (group) => {
    for (const family of group) {
      if (!loads.has(family)) loads.set(family, loadFamily(family, "regular"));
      if (await loads.get(family)) {
        available.add(family);
        break;
      }
    }
  });
  // Reserve the document's byte budget for the regular faces and script fallbacks first,
  // then load emphasis variants for explicit document families ahead of generic fallbacks.
  const ordered = [
    ...families.filter((family) => available.has(family)),
    ...[...available].filter((family) => !families.includes(family)),
  ];
  const variants = ordered.flatMap((family) => styles.map((style) => ({ family, style })));
  await loadFontsConcurrently(variants, ({ family, style }) => loadFamily(family, style));
}

const fontStyleNames = { regular: "Regular", bold: "Bold", italic: "Italic", boldItalic: "Bold Italic" };

const craftInputScriptPatterns = [
  ["korean", /\p{Script=Hangul}/u],
  ["japanese", /[\p{Script=Hiragana}\p{Script=Katakana}]/u],
  ["chinese", /[\p{Script=Han}\p{Script=Bopomofo}]/u],
];

export function detectCraftInputScripts(text) {
  if (typeof text !== "string" || !text) return [];
  const scripts = [];
  for (const [script, pattern] of craftInputScriptPatterns) {
    if (pattern.test(text)) scripts.push(script);
  }
  return scripts;
}

const craftEditChords = {
  undo: { key: "z", code: "KeyZ", keyCode: 90, shiftKey: false },
  redo: { key: "z", code: "KeyZ", keyCode: 90, shiftKey: true },
  selectAll: { key: "a", code: "KeyA", keyCode: 65, shiftKey: false },
};

export function dispatchCraftEditCommand(canvas, command) {
  const spec = craftEditChords[command];
  if (!spec || !canvas) return false;
  const active = document.activeElement;
  const target = active && active !== document.body && active !== document.documentElement ? active : canvas;
  const { keyCode, ...chord } = spec;
  const init = { ...chord, metaKey: true, bubbles: true, cancelable: true };
  for (const type of ["keydown", "keyup"]) {
    const event = new KeyboardEvent(type, init);
    // eframe's hidden text input treats a zero keyCode as IME input and consumes the keydown.
    Object.defineProperty(event, "keyCode", { value: keyCode });
    target.dispatchEvent(event);
  }
  return true;
}

// A portal in a popup runs the host component in its opener's realm. In that
// case a window.postMessage reply would come from the opener, not the parent.
// Hand the port directly to the parent without trusting an additional window.
function offerCraftPort(connect) {
  const channel = new MessageChannel();
  parent.postMessage("taoffice-craft-ready", "*", [channel.port2]);
  connect(channel.port1);
}

// This script runs only inside the sandbox document. All files arrive over the instance's port.
export function connectCraft(app, init, fonts) {
  const canvas = document.querySelector("canvas[data-host=page]");
  const revisioned = ["gridcraft", "wordcraft", "deckcraft"].includes(app);
  if (revisioned) canvas.dataset.taofficeDocument = "";
  function connect(port) {
    const enableDocumentOpen = connectCraftDocumentOpen(port);
    let pictureChosen;
    const models = new Map();
    if (app === "pdfcraft") {
      const fetch = window.fetch.bind(window);
      window.fetch = (input, options) => {
        const name = typeof input === "string" && /^models\/(text-detection\.onnx|text-recognition\.onnx)$/.exec(input)?.[1];
        if (!name) return fetch(input, options);
        if (!models.has(name)) {
          let resolve;
          const promise = new Promise((done) => { resolve = done; });
          models.set(name, { promise, resolve });
          port.postMessage({ type: "model", name });
        }
        return models.get(name).promise.then((bytes) => new Response(bytes, { status: bytes ? 200 : 404 }));
      };
    }
    let file;
    let languages, languageReady = false;
    let languageChange = Promise.resolve();
    let workspaceDocuments = [], canNew = false, canClose = false, canSwitch = false;
    let lastSyncedDocuments = [];
    let documentsVersion = 0;
    let documentsChange = Promise.resolve();
    let workbookOpen = false;
    let openedNotified = false;
    let displayName;
    function updateLanguage() {
      if (!languageReady || !languages) return;
      languageChange = languageChange.then(() => applyCraftLanguage(app, window[app], languages)).catch(fail);
      return languageChange;
    }
    function updateDocuments(explicitVersion) {
      if (!languageReady || (app === "gridcraft" && !workbookOpen)) return;
      const api = window[app];
      const version = typeof explicitVersion === "number" && Number.isFinite(explicitVersion)
        ? explicitVersion
        : ++documentsVersion;
      const snapshot = workspaceDocuments.slice();
      const payload = { documents: snapshot, canNew, canClose, canSwitch, displayName };
      const postReady = openedNotified;
      if (revisioned && typeof api?.execute === "function") {
        const pending = documentsChange.then(async () => {
          if (version < documentsVersion) return;
          await api.execute("taoffice.workspaceDocuments", payload);
          if (version >= documentsVersion) {
            lastSyncedDocuments = snapshot;
            if (postReady) port.postMessage({ type: "documentsSynced", version });
          }
        });
        documentsChange = pending.catch((error) => {
          if (!postReady) return;
          if (version < documentsVersion) return;
          port.postMessage({
            type: "documentsError",
            version,
            message: String(error?.message ?? error),
            retryable: true,
            retainedCount: lastSyncedDocuments.length,
          });
        });
        // Preserve initial open errors for GridCraft before the workbook finishes opening.
        if (app === "gridcraft" && !postReady) return pending;
      } else if (app === "pdfcraft" && typeof api?.request === "function") {
        documentsChange = documentsChange
          .then(async () => {
            if (version < documentsVersion) return;
            await api.request("taoffice.workspaceDocuments", payload);
            if (version >= documentsVersion) {
              lastSyncedDocuments = snapshot;
              if (postReady) port.postMessage({ type: "documentsSynced", version });
            }
          })
          .catch((error) => {
            if (!postReady || version < documentsVersion) return;
            port.postMessage({
              type: "documentsError",
              version,
              message: String(error?.message ?? error),
              retryable: true,
              retainedCount: lastSyncedDocuments.length,
            });
          });
      }
      return documentsChange;
    }
    let started = false;
    // Returning focus to the iframe can leave its body as the focused DOM node.
    window.addEventListener("focus", () => {
      if (started && document.activeElement === document.body) canvas.focus({ preventScroll: true });
    });
    const fontRequests = new Map();
    const scriptFallbacks = new Set();
    let fontRequestId = 0;
    let fontEngineReady, resolveFontEngine, preparedFonts;
    const fontEngine = new Promise((resolve) => { resolveFontEngine = resolve; });
    function finishFontEngine(ready) {
      fontEngineReady = ready;
      resolveFontEngine(ready);
    }
    async function loadFont(family, style) {
      if (fontEngineReady === false) return false;
      const prefetched = fontEngineReady === undefined;
      if (!prefetched && fonts.hasDocumentFont(family, fontStyleNames[style])) return true;
      if (prefetched) performance.mark("taoffice-document-font-prefetch", { detail: { family, style } });
      const bytes = await new Promise((resolve) => {
        const id = ++fontRequestId;
        fontRequests.set(id, resolve);
        port.postMessage({ type: "font", id, family, style });
      });
      if (!(await fontEngine)) return false;
      if (prefetched && fonts.hasDocumentFont(family, fontStyleNames[style])) return true;
      const added = Boolean(bytes && fonts.addDocumentFont(family, new Uint8Array(bytes)));
      if (added) performance.mark("taoffice-document-font", { detail: { family, style } });
      return added;
    }
    function ensureInputScriptFonts(text) {
      if (!started || !fonts || !text) return;
      for (const script of detectCraftInputScripts(text)) {
        if (scriptFallbacks.has(script)) continue;
        scriptFallbacks.add(script);
        port.postMessage({ type: "scriptFallback", script });
      }
    }
    window.addEventListener("paste", (event) => {
      ensureInputScriptFonts(event.clipboardData?.getData("text/plain") ?? "");
    }, true);
    window.addEventListener("compositionend", (event) => {
      ensureInputScriptFonts(event.data ?? "");
    }, true);
    window.addEventListener("input", (event) => {
      ensureInputScriptFonts(event.data ?? "");
    }, true);
    let serializing = false;
    let saveId;
    let saveCopy = false;
    // Save As uses the desktop chooser even when the editor's web UI offers a download.
    window.addEventListener("keydown", (event) => {
      if (!started || event.isComposing || event.altKey || !(event.metaKey || event.ctrlKey)
        || !event.shiftKey || event.key.toLowerCase() !== "s") return;
      event.preventDefault();
      event.stopImmediatePropagation();
      if (event.repeat || serializing) return;
      saveCopy = true;
      serializing = true;
      window[app].execute("file.save", {}).catch(fail).finally(() => { serializing = false; saveCopy = false; });
    }, true);
    function fail(error) { port.postMessage({ type: "error", message: String(error?.message ?? error) }); }
    canvas.addEventListener(app + ":ready", async () => {
      try {
        const expected = file.name;
        languageReady = true;
        finishFontEngine(true);
        await Promise.all([updateLanguage(), updateDocuments(), preparedFonts]);
        canvas.dispatchEvent(new CustomEvent(app + ":open", { detail: file }));
        file = null;
        // ready means that the engine accepts bytes. Wait for its active document to change.
        const until = performance.now() + 45000;
        do {
          const api = window[app];
          if (typeof api?.docInspect === "function") {
            const info = app === "wordcraft" ? await api.uiInspect() : await api.docInspect().catch((error) => {
              if (app === "gridcraft" && /no workbook open/i.test(String(error))) return {};
              throw error;
            });
            const active = info.documents?.find((doc) => doc.active) ?? info;
            if (active?.path === expected || active?.title === expected || active?.name === expected) {
              // GridCraft rejects workspace commands until its first workbook is active.
              if (app === "gridcraft") {
                workbookOpen = true;
                await updateDocuments();
              }
              openedNotified = true;
              port.postMessage({ type: "opened" });
              return;
            }
          }
          await new Promise((resolve) => setTimeout(resolve, 120));
        } while (performance.now() < until);
        throw new Error("The editor could not open " + expected);
      } catch (error) { fail(error); }
    });
    canvas.addEventListener(app + ":failed", (e) => {
      finishFontEngine(false);
      fail(e.detail.error);
    });
    window.addEventListener("taoffice:toolbar", (event) => {
      const state = event.detail?.state;
      if (typeof state === "string" && state.length <= 16384) port.postMessage({ type: "toolbar", state });
    });
    canvas.addEventListener(app + ":dirty", (e) => {
      if (!revisioned && e.detail.dirty) port.postMessage({ type: "edited" });
    });
    canvas.addEventListener(app + ":document-state", (e) => {
      const { docUid, epoch, dirty } = e.detail;
      port.postMessage({ type: "documentState", docUid, epoch, dirty });
    });
    canvas.addEventListener(app + ":draft-snapshot", ({ detail }) => {
      const { requestId, docUid, epoch, bytes } = detail;
      port.postMessage({ type: "draftBytes", requestId, docUid, epoch, bytes }, [bytes]);
    });
    for (const view of ["versions", "drafts"]) {
      canvas.addEventListener("taoffice:recovery-" + view, () => port.postMessage({ type: "recovery", view }));
    }
    canvas.addEventListener(app + ":save", (e) => {
      const { bytes, name, saveAs, export: exported } = e.detail;
      const [docUid, epoch] = revisioned && typeof e.detail.id === "string"
        ? e.detail.id.split(":").map(Number) : [e.detail.docUid, e.detail.epoch];
      const buffer = bytes instanceof ArrayBuffer ? bytes : new Uint8Array(bytes).buffer;
      // A PDF from these editors is always a derived copy. The
      // pinned hosts differ in whether they mark it as an export.
      if (revisioned && (exported === true || (typeof name === "string" && /\.pdf$/i.test(name)))) {
        port.postMessage({ type: "exportDocument", name, bytes: buffer }, [buffer]);
        return;
      }
      port.postMessage({ type: "saveDocument", saveId, name, saveAs: saveAs || saveCopy, exported, docUid, epoch, bytes: buffer }, [buffer]);
    });
    port.onmessage = async ({ data }) => {
      try {
        if (data.type === "font" && fontRequests.has(data.id)) {
          fontRequests.get(data.id)(data.bytes);
          fontRequests.delete(data.id);
        } else if (data.type === "scriptFallback" && fonts && data.family && data.bytes) {
          if (await fontEngine) {
            const added = Boolean(fonts.addDocumentFont(data.family, new Uint8Array(data.bytes)));
            if (added) {
              performance.mark("taoffice-document-font", { detail: { family: data.family, style: "regular", onDemand: true } });
              window.dispatchEvent(new Event("resize"));
            }
          }
        } else if (data.type === "pictureChosen" && pictureChosen) {
          pictureChosen(data);
        } else if (data.type === "editCommand" && started) {
          dispatchCraftEditCommand(canvas, data.command);
        } else if (data.type === "model" && models.has(data.name)) {
          models.get(data.name).resolve(data.bytes);
          models.delete(data.name);
        } else if (data.type === "start" && !started) {
          started = true;
          if (app === "deckcraft" && data.canChoosePicture) {
            pictureChosen = connectCraftPicturePicker(port, canvas);
          }
          // Even on older hosts, embedded New must never replace the bound document.
          canNew = revisioned || data.canNew === true;
          displayName = data.displayName;
          canClose = data.canClose === true;
          canSwitch = data.canSwitch === true;
          workspaceDocuments = Array.isArray(data.documents) ? data.documents : [];
          enableDocumentOpen({ open: data.canOpen, new: canNew, close: canClose, switch: canSwitch });
          canvas.toggleAttribute("data-recovery-versions", data.canRestore === true);
          canvas.toggleAttribute("data-recovery-drafts", data.canRecover === true);
          languages = data.languages;
          if (typeof data.toolbar === "string" && data.toolbar.length <= 16384) {
            canvas.setAttribute("data-taoffice-toolbar", data.toolbar);
          }
          file = { name: data.name, bytes: data.bytes };
          // Host font reads can overlap WASM startup. Register the faces once the
          // engine exposes its bundled fonts and before it opens the document.
          preparedFonts = fonts && loadCraftFonts(data.fontPlan, loadFont);
          port.postMessage({ type: "starting" });
          // Liveness heartbeat while the (potentially very large) module
          // compiles: the host re-arms its opening watchdog on every message,
          // so a dead sandbox process stops heartbeating and is reported as
          // failed instead of freezing on the opening frame.
          const heartbeat = setInterval(() => port.postMessage({ type: "starting" }), 250);
          try {
            const wasm = data.wasm instanceof Blob ? await data.wasm.arrayBuffer() : data.wasm;
            await init({ module_or_path: wasm });
          } catch (error) {
            finishFontEngine(false);
            throw error;
          } finally {
            clearInterval(heartbeat);
          }
        } else if (data.type === "documents") {
          workspaceDocuments = Array.isArray(data.documents) ? data.documents : [];
          if (typeof data.version === "number" && data.version > documentsVersion) {
            documentsVersion = data.version;
          }
          await updateDocuments(data.version);
        } else if (data.type === "disconnect") {
          pictureChosen?.dispose?.();
          pictureChosen = undefined;
        } else if (data.type === "language") {
          languages = data.languages;
          await updateLanguage();
        } else if (data.type === "saveAck" && revisioned) {
          const result = await window[app].execute("taoffice.confirmSave", { docUid: data.docUid, epoch: data.epoch })
            .catch(() => null);
          port.postMessage({ type: "saveConfirmed", id: data.id, clean: result?.clean === true });
        } else if (data.type === "saveCancelled" && app === "deckcraft") {
          await window[app].execute("taoffice.cancelSave", { docUid: data.docUid, epoch: data.epoch }).catch(() => {});
        } else if (data.type === "draftSnapshot" && started && revisioned) {
          const { requestId, docUid, epoch, settle } = data;
          try {
            const result = await window[app].execute("taoffice.draftSnapshot", { requestId, docUid, epoch, settle });
            if (result?.status !== "snapshot") {
              port.postMessage({ type: "draftUnavailable", requestId, reason: result?.status });
            }
          } catch (error) {
            port.postMessage({ type: "draftUnavailable", requestId, message: String(error?.message ?? error) });
          }
        } else if (data.type === "save" && started) {
          if (serializing) {
            port.postMessage({ type: "error", saveId: data.id, message: "Save already in progress. Try again." });
            return;
          }
          serializing = true;
          saveId = data.id;
          try {
            await window[app].execute("file.save", {});
          } catch (error) {
            port.postMessage({ type: "error", saveId, message: String(error?.message ?? error) });
          } finally {
            serializing = false;
            saveId = undefined;
          }
        }
      } catch (error) { fail(error); }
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
