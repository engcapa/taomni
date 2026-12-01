const { useEffect, useRef } = globalThis.__taomniHost.React;

const asset = (file) => new URL(file, import.meta.url).href;
const MAX_ASSETS = 32 * 1024 * 1024;

function readAppearance(frame) {
  const root = frame.ownerDocument.documentElement;
  const styles = frame.ownerDocument.defaultView.getComputedStyle(root);
  return {
    dark: styles.colorScheme.includes("dark"),
    fontSize: Math.min(18, Math.max(10, parseFloat(styles.getPropertyValue("--taomni-ui-font-size")) || 12)),
  };
}

export function useDrawioCanvas({ input, onEvent, onError }) {
  const frame = useRef(null);
  const session = useRef(null);
  const latest = useRef(null);
  latest.current = { onEvent, onError };

  useEffect(() => {
    const element = frame.current;
    const doc = element.ownerDocument;
    const view = doc.defaultView;
    const abort = new AbortController();
    const requests = new Map();
    const current = { port: null, requests };
    session.current = current;
    const loading = view.setTimeout(() => latest.current.onError(new Error("Could not start the draw.io editor.")), 45_000);
    async function load() {
      try {
        const response = await fetch(asset("./drawio-resources.zip"), { signal: abort.signal });
        if (!response.ok) throw new Error("Could not load draw.io resources.");
        const assets = await response.arrayBuffer();
        if (assets.byteLength > MAX_ASSETS) throw new Error("draw.io resources exceed the limit.");
        if (!abort.signal.aborted) current.port.postMessage({
          type: "open", ...input, assets, theme: readAppearance(element),
        }, [assets]);
      } catch (error) {
        view.clearTimeout(loading);
        if (!abort.signal.aborted) latest.current.onError(error);
      }
    }
    function connect(event) {
      if (current.port || event.source !== element.contentWindow || event.origin !== "null"
        || event.data?.type !== "taoffice-drawio-ready") return;
      const channel = new MessageChannel();
      current.port = channel.port1;
      current.port.onmessage = ({ data }) => {
        if (abort.signal.aborted || !data) return;
        const request = typeof data.id === "string" && requests.get(data.id);
        if (request) {
          if (data.type === "error") request.fail(new Error(data.message));
          if (data.type === request.type) request.complete(data);
        } else if (data.type === "ready") {
          void load();
        } else if (data.type === "error") {
          view.clearTimeout(loading);
          latest.current.onError(new Error(data.message));
        } else if (["loaded", "change", "command"].includes(data.type)) {
          if (data.type === "loaded") view.clearTimeout(loading);
          latest.current.onEvent(data);
        }
      };
      element.contentWindow.postMessage({ type: "taoffice-drawio-connect" }, "*", [channel.port2]);
    }
    const appearance = new MutationObserver(() => {
      current.port?.postMessage({ type: "theme", theme: readAppearance(element) });
    });
    appearance.observe(doc.documentElement, { attributes: true, attributeFilter: ["style", "data-app-theme"] });
    view.addEventListener("message", connect);
    element.src = asset("./drawio-editor.sandbox.html");
    return () => {
      abort.abort();
      view.removeEventListener("message", connect);
      view.clearTimeout(loading);
      appearance.disconnect();
      current.port?.close();
      for (const request of requests.values()) request.fail(new DOMException("The editor closed.", "AbortError"));
      session.current = null;
    };
  }, [input]);

  return {
    frame,
    send(message) { session.current?.port?.postMessage(message); },
    read(type) {
      const active = session.current;
      if (!active?.port) return Promise.reject(new Error("The draw.io editor is still loading."));
      const id = crypto.randomUUID();
      return new Promise((resolve, reject) => {
        const settle = (callback) => (value) => {
          clearTimeout(timer);
          active.requests.delete(id);
          callback(value);
        };
        const complete = settle(resolve);
        const fail = settle(reject);
        const timer = setTimeout(() => fail(new Error("The draw.io editor did not respond.")), 15_000);
        active.requests.set(id, { type, complete, fail });
        active.port.postMessage({ type, id });
      });
    },
  };
}
