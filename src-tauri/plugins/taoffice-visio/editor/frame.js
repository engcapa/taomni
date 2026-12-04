/* diagrams.net owns the graph, pages, selection, clipboard and undo stack. */
(() => {
  let port;
  let ui;
  let observing = false;
  let scheduled = false;
  let lastXml;
  let savedXml;
  const send = (type, data = {}) => port.postMessage({ type, ...data });

  function snapshot() {
    const node = ui.getXmlFileData(true, false, true);
    // Draw.io derives these offsets from the editor viewport. They have no
    // effect on document geometry and can change on an application resize.
    for (const model of node.tagName === "mxGraphModel" ? [node] : node.querySelectorAll("diagram > mxGraphModel")) {
      model.removeAttribute("dx");
      model.removeAttribute("dy");
    }
    return mxUtils.getXml(node, "\n");
  }

  function publish() {
    scheduled = false;
    const xml = snapshot();
    if (xml !== lastXml) {
      lastXml = xml;
      setModified(xml !== savedXml);
      send("change", { xml });
    }
  }

  function setModified(modified) {
    const file = ui.getCurrentFile();
    if (file.isModified() !== modified) file.setModified(modified);
    ui.editor.setModified(modified);
  }

  function changed() {
    if (!observing || scheduled) return;
    scheduled = true;
    queueMicrotask(() => {
      if (!scheduled) return;
      try { publish(); } catch (error) { send("error", { message: error.message }); }
    });
  }

  function request(action, format) {
    if (!observing) return;
    if (ui.editor.graph.isEditing()) ui.editor.graph.stopEditing(false);
    publish();
    send("command", { action, format });
  }

  function theme({ dark, fontSize }) {
    document.documentElement.dataset.theme = dark ? "dark" : "light";
    document.documentElement.style.setProperty("--diagram-ui-font-size", fontSize + "px");
    if (ui) ui.setDarkMode(dark);
  }

  function open(data) {
    urlParams.dark = data.theme.dark ? "1" : "0";
    mxClient.language = data.locale === "zh-CN" ? "zh" : "en";
    const assets = installDrawioAssets(data.assets);
    mxResources.parse(assets.text("resources/dia.txt"));
    if (mxClient.language === "zh") mxResources.parse(assets.text("resources/dia_zh.txt"));
    Editor.enableServiceWorker = false;
    Editor.useLocalStorage = false;
    window.ICONSEARCH_PATH = null;
    mxStencilRegistry.allowEval = false;
    mxCodec.allowEval = false;
    App.prototype.load = function() {};
    ui = new App(new Editor(false), document.body, false);
    ui.restoreLibraries();
    const graph = ui.editor.graph;
    const openLink = graph.openLink;
    graph.openLink = function(link, ...args) {
      if (typeof link === "string" && link.startsWith("data:page/id,")) return openLink.call(this, link, ...args);
    };
    const file = new LocalFile(ui, data.xml, data.name);
    file.isEditable = () => data.writable;
    file.isAutosave = () => false;
    file.isRenamable = () => false;
    if (!ui.fileLoaded(file, true)) throw ui.fileLoadedError ?? new Error("Invalid diagram.");
    ui.editor.setAutosave(false);
    for (const [name, command, format] of [
      ["save", "save"], ["saveAs", "saveCopy"],
      ["exportXml", "export", "drawio"], ["exportVsdx", "export", "vsdx"], ["exportSvg", "export", "svg"],
    ]) {
      const action = ui.actions.get(name);
      if (action) action.funct = () => request(command, format);
    }
    const exportMenu = ui.menus.get("exportAs");
    if (exportMenu) exportMenu.funct = (menu, parent) => {
      ui.menus.addMenuItems(menu, ["exportXml", "exportVsdx", "exportSvg"], parent);
    };
    for (const name of ["new", "open", "openRecent", "rename", "move", "publish", "share", "synchronize", "plugins", "autosave"]) {
      ui.actions.get(name)?.setEnabled(false);
    }
    installDiagramMenu(ui, data.locale);
    const editor = ui.editor;
    graph.model.addListener(mxEvent.CHANGE, changed);
    for (const kind of [mxEvent.ADD, mxEvent.UNDO, mxEvent.REDO]) editor.undoManager.addListener(kind, changed);
    ui.addListener("viewStateChanged", changed);
    graph.container.setAttribute("aria-label", data.canvasLabel);
    graph.container.tabIndex = 0;
    theme(data.theme);
    lastXml = snapshot();
    savedXml = lastXml;
    observing = data.writable;
    send("loaded", { xml: lastXml });
  }

  function incoming({ data }) {
    try {
      if (data.type === "open" && !ui) open(data);
      else if (data.type === "theme") theme(data.theme);
      else if (data.type === "snapshot" && ui) {
        if (ui.editor.graph.isEditing()) ui.editor.graph.stopEditing(false);
        publish();
        send("snapshot", { id: data.id, xml: lastXml });
      } else if (data.type === "svg" && ui) {
        const graph = ui.editor.graph;
        const node = graph.getSvg(null, 1, 10, false, true, true, true, null, null, false, false, "light", null, null, false, true);
        send("svg", { id: data.id, svg: new XMLSerializer().serializeToString(node) });
      } else if (data.type === "saved" && ui && data.xml === lastXml) {
        savedXml = lastXml;
        setModified(false);
      }
    } catch (error) {
      send("error", { id: data.id, message: error?.message ?? String(error) });
    }
  }

  window.addEventListener("message", function connect(event) {
    if (port || event.source !== window.parent || event.data?.type !== "taoffice-drawio-connect" || !event.ports[0]) return;
    port = event.ports[0];
    window.removeEventListener("message", connect);
    port.onmessage = incoming;
    send("ready");
  });
  document.addEventListener("click", (event) => {
    if (event.target.closest?.("a[href]")) event.preventDefault();
  }, true);
  window.addEventListener("keydown", (event) => {
    if (!ui || event.isComposing || event.altKey || event.key.toLowerCase() !== "s"
      || !(mxClient.IS_MAC ? event.metaKey : event.ctrlKey)) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    if (observing && !event.repeat) request(event.shiftKey ? "saveCopy" : "save");
  }, true);
  window.parent.postMessage({ type: "taoffice-drawio-ready" }, "*");
})();
