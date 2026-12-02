import { MAX_OFFICE_BYTES } from "../../../crates/taomni-plugin-api/frontend/taofficeLimits.ts";
import workerSource from "./raster.worker.js?raw";

const engineUrl = new URL(/* @vite-ignore */ "./heif.wasm", import.meta.url);
const maxBytes = 32 * 1024 * 1024;

export async function openRasterSession(source, signal) {
  const file = await source.read();
  signal.throwIfAborted();
  if (!file.size || file.size > MAX_OFFICE_BYTES) throw new Error("limits");
  const response = await fetch(engineUrl, { signal });
  if (!response.ok) throw new Error("engine");
  const [input, wasm] = await Promise.all([file.arrayBuffer(), response.arrayBuffer()]);
  signal.throwIfAborted();
  const url = URL.createObjectURL(new Blob([workerSource], { type: "text/javascript" }));
  let worker;
  try {
    worker = new Worker(url, { name: "TaOffice Image" });
  } finally {
    URL.revokeObjectURL(url);
  }
  let closed = false;
  let counter = 0;
  let pending;

  function settle(finish) {
    if (!pending) return;
    const request = pending;
    pending = undefined;
    clearTimeout(request.timer);
    finish(request);
  }

  function close(reason = new DOMException("Image session closed", "AbortError")) {
    if (closed) return;
    closed = true;
    signal.removeEventListener("abort", abort);
    worker.terminate();
    settle(({ reject }) => reject(reason));
  }

  function abort() {
    close(signal.reason);
  }

  signal.addEventListener("abort", abort, { once: true });
  worker.onerror = (event) => {
    event.preventDefault();
    close(new Error("engine"));
  };
  worker.onmessageerror = () => close(new Error("engine"));
  worker.onmessage = ({ data }) => {
    if (data?.id !== pending?.id) return;
    settle(({ resolve, reject }) => {
      const { error, pixels, width, height } = data;
      if (error) return reject(new Error(error));
      if (!(pixels instanceof ArrayBuffer) || !pixels.byteLength || pixels.byteLength > maxBytes
        || !Number.isSafeInteger(width) || width < 1 || width > 8192
        || !Number.isSafeInteger(height) || height < 1 || height > 8192) {
        return reject(new Error("engine"));
      }
      resolve({ bytes: new Uint8Array(pixels), width, height });
    });
  };

  function request(payload, transfers = []) {
    if (closed || pending) return Promise.reject(new Error("engine"));
    return new Promise((resolve, reject) => {
      const id = ++counter;
      const timer = setTimeout(() => close(new Error("timeout")), 25_000);
      pending = { id, timer, resolve, reject };
      try { worker.postMessage({ id, ...payload }, transfers); }
      catch { close(new Error("engine")); }
    });
  }

  try {
    const initial = await request({ input, wasm, edits: [], output: "preview" }, [input, wasm]);
    return { initial, close, render: (edits, output) => request({ edits, output }) };
  } catch (failure) {
    close();
    throw failure;
  }
}
