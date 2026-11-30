import workerAsset from "./wordEngine.worker.js?worker&url";

const wasmAsset = new URL(/* @vite-ignore */ "./word-edit.wasm", import.meta.url);

async function readLocalAsset(url, signal) {
  const response = await fetch(url, { signal });
  if (!response.ok) throw new Error("Could not load the signed Word engine.");
  return response.arrayBuffer();
}

export async function openWordEngine(signal) {
  const [script, wasm] = await Promise.all([readLocalAsset(workerAsset, signal), readLocalAsset(wasmAsset, signal)]);
  signal.throwIfAborted();
  const url = URL.createObjectURL(new Blob([script], { type: "text/javascript" }));
  let worker;
  try {
    worker = new Worker(url, { type: "module", name: "TaOffice Word" });
  } finally {
    URL.revokeObjectURL(url);
  }
  let nextWasm = wasm;
  let sequence = 0;
  let pending;
  let closed = false;
  const cancel = () => close();

  function settle(value) {
    if (!pending) return;
    const task = pending;
    pending = null;
    clearTimeout(task.timer);
    task.resolve(value);
  }

  function close() {
    if (closed) return;
    closed = true;
    signal.removeEventListener("abort", cancel);
    worker.terminate();
    settle(null);
  }

  worker.onmessage = ({ data }) => {
    if (data?.id === pending?.id) settle(data.output instanceof ArrayBuffer ? new Uint8Array(data.output) : null);
  };
  worker.onerror = (event) => { event.preventDefault(); close(); };
  worker.onmessageerror = close;
  signal.addEventListener("abort", cancel, { once: true });
  return {
    format(bytes, operation) {
      if (closed || pending) return Promise.resolve(null);
      const id = ++sequence;
      const input = bytes.slice().buffer;
      const engine = nextWasm;
      nextWasm = null;
      return new Promise((resolve) => {
        pending = { id, resolve, timer: setTimeout(close, 15_000) };
        try { worker.postMessage({ id, bytes: input, wasm: engine, operation }, engine ? [input, engine] : [input]); }
        catch { close(); }
      });
    },
  };
}
