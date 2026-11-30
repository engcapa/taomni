const { useEffect, useRef, useState } = globalThis.__taomniHost.React;

function navigate(frame) {
  if (globalThis.__taomniHost.sandboxedModuleDocuments) {
    frame.src = new URL(/* @vite-ignore */ "./drawio-editor.sandbox.html", import.meta.url).href;
    return;
  }
  const script = new URL(/* @vite-ignore */ "./drawio-editor.js", import.meta.url).href;
  const policy = "default-src 'none'; script-src " + script
    + "; img-src data:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'";
  frame.srcdoc = '<!doctype html><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="'
    + policy + '"><style>html,body{margin:0}#canvas{position:absolute;inset:0;overflow:auto}</style>'
    + '<div id="canvas"></div><script src="' + script + '"></script>';
}

export function useDrawioCanvas({ getPage, stateKey, writable, onEvent, onError }) {
  const frame = useRef(null);
  const channel = useRef(null);
  const generation = useRef(0);
  const requested = useRef(null);
  const timer = useRef(null);
  const latest = useRef(null);
  const [connected, setConnected] = useState(false);
  latest.current = { getPage, onEvent, onError, stateKey };

  useEffect(() => {
    const endpoint = frame.current;
    if (!endpoint) return;
    const owner = endpoint.ownerDocument.defaultView;
    let port;
    function connect(event) {
      if (port || event.source !== endpoint.contentWindow || event.data?.type !== "taoffice-drawio-ready") return;
      const pipe = new MessageChannel();
      port = pipe.port1;
      channel.current = port;
      port.onmessage = ({ data }) => {
        if (channel.current !== port) return;
        if (data?.type === "ready") {
          clearTimeout(timer.current);
          setConnected(true);
        } else if (data?.generation === generation.current && requested.current === latest.current.stateKey) {
          if (data.type === "error" || data.type === "loaded") clearTimeout(timer.current);
          latest.current.onEvent(data);
        }
      };
      endpoint.contentWindow.postMessage({ type: "taoffice-drawio-connect" }, "*", [pipe.port2]);
    }
    owner.addEventListener("message", connect);
    timer.current = setTimeout(() => latest.current.onError(), 25_000);
    navigate(endpoint);
    return () => {
      owner.removeEventListener("message", connect);
      clearTimeout(timer.current);
      channel.current = null;
      port?.close();
    };
  }, []);

  useEffect(() => {
    if (!connected) return;
    clearTimeout(timer.current);
    generation.current++;
    requested.current = stateKey;
    try {
      const input = latest.current.getPage();
      channel.current?.postMessage({ type: "load", generation: generation.current, writable, ...input });
      timer.current = setTimeout(() => latest.current.onError(), 25_000);
    } catch (error) {
      latest.current.onError(error.message);
    }
    return () => clearTimeout(timer.current);
  }, [connected, stateKey, writable]);

  return {
    frame,
    send(message) { channel.current?.postMessage({ ...message, generation: generation.current }); },
  };
}
