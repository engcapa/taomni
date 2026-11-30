/* global Graph, mxCodec, mxEvent, mxUtils, mxGeometry, mxStencil */
(() => {
  const encode = (model) => new XMLSerializer().serializeToString(new mxCodec().encode(model));
  let port;
  let graph;
  let generation;
  let snapshot;
  let writable = false;
  let nextShape = 0;

  function post(type, data) {
    port.postMessage({ type, generation, ...data });
  }

  function reportSelection() {
    const cell = graph.getSelectionCell();
    if (!cell) {
      post("selection", { selection: null });
      return;
    }
    const geometry = graph.getModel().getGeometry(cell);
    const style = graph.getCellStyle(cell);
    const node = document.createElement("template");
    if (graph.isHtmlLabel(cell)) node.innerHTML = graph.getLabel(cell);
    else node.content.textContent = graph.getLabel(cell);
    post("selection", { selection: {
      id: cell.id, vertex: graph.getModel().isVertex(cell), value: node.content.textContent ?? "",
      fillColor: style.fillColor ?? "none", strokeColor: style.strokeColor ?? "none",
      x: geometry?.x ?? 0, y: geometry?.y ?? 0, width: geometry?.width ?? 0, height: geometry?.height ?? 0,
    } });
  }

  function center() {
    const bounds = graph.getGraphBounds();
    if (!bounds.width || !bounds.height) return;
    const view = graph.getView();
    const scale = Math.max(0.05, Math.min(1,
      (graph.container.clientWidth - 64) / bounds.width * view.scale,
      (graph.container.clientHeight - 64) / bounds.height * view.scale));
    view.scaleAndTranslate(scale, 32 / scale - bounds.x / view.scale + view.translate.x,
      32 / scale - bounds.y / view.scale + view.translate.y);
  }

  function load(message) {
    generation = message.generation;
    writable = message.writable;
    graph?.destroy();
    const host = document.getElementById("canvas");
    host.replaceChildren();
    const model = mxUtils.parseXml(message.xml);
    graph = new Graph(host);
    graph.setHtmlLabels(true);
    graph.setEnabled(true);
    graph.setCellsMovable(writable);
    graph.setCellsResizable(writable);
    graph.setCellsEditable(writable);
    graph.setCellsBendable(writable);
    graph.setCellsDisconnectable(writable);
    graph.setDisconnectOnMove(false);
    graph.setConnectable(writable);
    graph.setGridEnabled(false);
    graph.enableFlowAnimation = false;
    graph.view.allowEval = false;
    mxStencil.allowEval = false;
    const background = model.documentElement.getAttribute("background");
    host.style.backgroundColor = background && background !== "none" ? background : "white";
    if (model.documentElement.getAttribute("shadow") === "1") graph.shadowVisible = true;
    new mxCodec(model).decode(model.documentElement, graph.getModel());
    center();
    snapshot = encode(graph.getModel());
    graph.getModel().addListener(mxEvent.CHANGE, () => {
      const xml = encode(graph.getModel());
      if (snapshot !== xml) {
        post("mutation", { previous: snapshot, xml });
        snapshot = xml;
        reportSelection();
      }
    });
    graph.getSelectionModel().addListener(mxEvent.CHANGE, reportSelection);
    const cell = message.selected && graph.getModel().getCell(message.selected);
    if (cell) graph.setSelectionCell(cell);
    post("loaded", {});
  }

  function richLabel(cell, text) {
    const template = document.createElement("template");
    template.innerHTML = graph.getLabel(cell);
    const walker = document.createTreeWalker(template.content, NodeFilter.SHOW_TEXT);
    const nodes = [];
    while (walker.nextNode()) nodes.push(walker.currentNode);
    if (!nodes.length || text.includes("\n")) return mxUtils.htmlEntities(text, false).replace(/\n/g, "<br>");
    let offset = 0;
    for (const [index, node] of nodes.entries()) {
      const end = index === nodes.length - 1 ? text.length : offset + node.data.length;
      node.data = text.slice(offset, end);
      offset = end;
    }
    return template.innerHTML;
  }

  function updateObject(model, cell, values) {
    model.beginUpdate();
    try {
      if (values.label !== undefined) {
        const label = graph.isHtmlLabel(cell)
          ? richLabel(cell, values.label) : values.label;
        graph.labelChanged(cell, label);
      }
      for (const key of ["fillColor", "strokeColor"]) {
        if (values[key] !== undefined) graph.setCellStyles(key, values[key], [cell]);
      }
      if (values.geometry && model.isVertex(cell)) {
        const geometry = model.getGeometry(cell)?.clone() ?? new mxGeometry();
        Object.assign(geometry, values.geometry);
        model.setGeometry(cell, geometry);
      }
    } finally {
      model.endUpdate();
    }
  }

  function run(message) {
    if (message.type === "load") {
      load(message);
      return;
    }
    if (!graph || generation !== message.generation) return;
    const model = graph.getModel();
    const selected = graph.getSelectionCells();
    const cell = message.id && model.getCell(message.id);
    if (message.type === "select") {
      graph.setSelectionCell(cell || null);
      if (cell) graph.scrollCellToVisible(cell);
    } else if (message.type === "zoom") {
      if (message.direction === "fit") center();
      else if (message.direction === "in") graph.zoomIn();
      else graph.zoomOut();
    } else if (writable && message.type === "update" && cell) {
      updateObject(model, cell, message.values);
    } else if (writable && message.type === "remove" && selected.length) {
      graph.removeCells(selected);
    } else if (writable && message.type === "add") {
      let id;
      do { id = "taoffice-shape-" + ++nextShape; } while (model.getCell(id));
      const inserted = graph.insertVertex(graph.getDefaultParent(), id, message.value, 40, 40, 120, 60,
        "rounded=1;whiteSpace=wrap;html=0;fillColor=#dae8fc;strokeColor=#6c8ebf;");
      graph.setSelectionCell(inserted);
      graph.scrollCellToVisible(inserted);
    }
  }

  function keys(event) {
    if (!graph || !writable || graph.isEditing() || event.isComposing || event.keyCode === 229 || event.defaultPrevented) return;
    const selected = graph.getSelectionCells();
    if (!selected.length) return;
    const delta = event.shiftKey ? 10 : 1;
    const arrows = { ArrowLeft: [-delta, 0], ArrowRight: [delta, 0], ArrowUp: [0, -delta], ArrowDown: [0, delta] };
    if (arrows[event.key] && !event.metaKey && !event.ctrlKey && !event.altKey) {
      graph.moveCells(selected.filter((cell) => graph.isCellMovable(cell)), ...arrows[event.key]);
      event.preventDefault();
    } else if (event.key === "Enter") {
      graph.startEditingAtCell(graph.getSelectionCell());
      event.preventDefault();
    }
  }

  addEventListener("message", function connect(event) {
    if (event.source !== parent || event.data?.type !== "taoffice-drawio-connect" || !event.ports[0]) return;
    removeEventListener("message", connect);
    port = event.ports[0];
    port.onmessage = ({ data }) => {
      try {
        run(data);
      } catch (error) {
        post("error", { message: String(error) });
      }
    };
    post("ready", {});
  });
  document.addEventListener("keydown", keys);
  addEventListener("pagehide", () => {
    graph?.destroy();
    port?.close();
  });
  parent.postMessage({ type: "taoffice-drawio-ready" }, "*");
})();
