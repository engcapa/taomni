const asset = (name) => new URL(name, import.meta.url).href;

export function startPdfWorkspace(surface, receive) {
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
  const requests = new Map();
  let port, accept, reject;
  let next = 0;
  const ready = new Promise((resolve, fail) => { accept = resolve; reject = fail; });
  const timeout = setTimeout(() => reject(Error("PDF editor startup timed out.")), 60000);

  function send(data, transfers = []) {
    if (signal.aborted) return Promise.reject(signal.reason);
    const request = ++next;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        requests.delete(request);
        reject(Error("The PDF editor did not answer."));
      }, 55000);
      requests.set(request, { resolve, reject, timer });
      try {
        port.postMessage({ ...data, request }, transfers);
      } catch (error) {
        clearTimeout(timer);
        requests.delete(request);
        reject(error);
      }
    });
  }

  function show(visible) {
    // A display:none ancestor can suspend the WebView animation loop.
    wrapper.style.opacity = visible ? "1" : "0";
    wrapper.style.pointerEvents = visible ? "auto" : "none";
    wrapper.inert = !visible;
  }

  function present(phase, visible) {
    wrapper.dataset.phase = phase;
    show(visible);
  }

  async function message({ data }) {
    if (signal.aborted) return;
    if (data.type === "reply") {
      const request = requests.get(data.request);
      if (!request) return;
      clearTimeout(request.timer);
      requests.delete(data.request);
      if (data.message) request.reject(Error(data.message));
      else request.resolve(data.doc);
    } else if (data.type === "connected") {
      try {
        const response = await fetch(asset("./craft-editor.wasm"), { signal });
        if (!response.ok) throw Error("Could not read the signed PDF runtime.");
        const wasm = await response.arrayBuffer();
        await send({ type: "start", wasm }, [wasm]);
        clearTimeout(timeout);
        accept();
      } catch (error) {
        reject(error);
      }
    } else if (data.type === "startupFailure") {
      reject(Error(data.message));
    } else if (data.type === "model" && ["text-detection.onnx", "text-recognition.onnx"].includes(data.name)) {
      const bytes = await fetch(asset("./" + data.name), { signal })
        .then((response) => response.ok ? response.arrayBuffer() : null).catch(() => null);
      if (!signal.aborted) port.postMessage({ type: "model", name: data.name, bytes }, bytes ? [bytes] : []);
    } else {
      receive(data, frame);
    }
  }

  function connect(event) {
    if (port || event.origin !== "null" || event.source !== frame.contentWindow || event.data !== "taoffice-craft-ready") return;
    if (event.ports.length === 1) {
      port = event.ports[0];
      port.onmessage = message;
      return;
    }
    const channel = new MessageChannel();
    port = channel.port1;
    port.onmessage = message;
    frame.contentWindow.postMessage("taoffice-craft-connect", "*", [channel.port2]);
  }

  function replyFont(id, bytes) {
    if (!signal.aborted && port) port.postMessage({ type: "font", id, bytes }, bytes ? [bytes] : []);
  }

  function forwardEditCommand(event) {
    const command = event.detail?.command;
    if (!port || wrapper.inert || doc.activeElement !== frame
      || !["undo", "redo", "selectAll"].includes(command)) return;
    event.preventDefault();
    port.postMessage({ type: "editCommand", command });
  }

  show(false);
  view.addEventListener("message", connect, { signal });
  view.addEventListener("taoffice:craft-edit-command", forwardEditCommand, { signal });
  frame.src = asset("./craft-editor.sandbox.html") + "#workspace";
  return {
    ready, send, present, replyFont,
    close() {
      clearTimeout(timeout);
      controller.abort();
      reject(signal.reason);
      for (const request of requests.values()) {
        clearTimeout(request.timer);
        request.reject(signal.reason);
      }
      requests.clear();
      port?.close();
      wrapper.remove();
    },
  };
}
