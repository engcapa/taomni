import workerAsset from "./slide-structure.worker.js?worker&url";

const wasmAsset = new URL(/* @vite-ignore */ "./presentation-wasm.wasm", import.meta.url);

export async function editSlidesInWorker(bytes, command, signal) {
  const read = async (url) => {
    const reply = await fetch(url, { signal });
    if (!reply.ok) throw new Error("The signed presentation engine could not be loaded.");
    return reply.arrayBuffer();
  };
  const [script, wasm] = await Promise.all([read(workerAsset), read(wasmAsset)]);
  signal.throwIfAborted();
  const url = URL.createObjectURL(new Blob([script], { type: "text/javascript" }));
  let worker;
  try {
    worker = new Worker(url, { type: "module", name: "TaOffice PowerPoint" });
  } finally {
    URL.revokeObjectURL(url);
  }
  const input = bytes.slice().buffer;
  return new Promise((resolve, reject) => {
    const abort = () => finish(reject, signal.reason);
    const timer = setTimeout(() => finish(reject, new Error("The slide operation timed out.")), 30_000);
    function finish(callback, value) {
      signal.removeEventListener("abort", abort);
      clearTimeout(timer);
      worker.terminate();
      callback(value);
    }
    signal.addEventListener("abort", abort, { once: true });
    worker.onmessage = ({ data }) => {
      if (!(data.bytes instanceof ArrayBuffer)) {
        finish(reject, new Error(data.error ?? "The presentation engine returned an incomplete result."));
      } else {
        finish(resolve, new Uint8Array(data.bytes));
      }
    };
    worker.onmessageerror = () => finish(reject, new Error("The presentation engine returned an incomplete result."));
    worker.onerror = (event) => {
      event.preventDefault();
      finish(reject, new Error("The presentation engine stopped."));
    };
    try { worker.postMessage({ wasm, bytes: input, command }, [wasm, input]); }
    catch (error) { finish(reject, error); }
  });
}
