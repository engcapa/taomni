import { MAX_OFFICE_BYTES } from "../../../crates/taomni-plugin-api/frontend/taofficeLimits.ts";
import workerUrl from "./workbook.worker.js?worker&url";

const WASM = new URL("./xlsx-wasm.wasm", import.meta.url);
const MAX_WORKBOOK_BYTES = MAX_OFFICE_BYTES;

async function readAsset(url, signal) {
  const response = await fetch(url, { signal });
  if (!response.ok) throw new Error("The signed workbook engine could not be loaded.");
  return response.arrayBuffer();
}

export async function openWorkbookWorker(source, signal) {
  const input = await source.read();
  if (input.size > MAX_WORKBOOK_BYTES) throw new Error("Workbook preview is limited to 512 MiB.");
  const [script, wasm, bytes] = await Promise.all([
    readAsset(workerUrl, signal), readAsset(WASM, signal), input.arrayBuffer(),
  ]);
  signal.throwIfAborted();
  const url = URL.createObjectURL(new Blob([script], { type: "text/javascript" }));
  let worker;
  try {
    worker = new Worker(url, { type: "module", name: "TaOffice Excel" });
  } finally {
    URL.revokeObjectURL(url);
  }
  let sequence = 0;
  let failure;
  const requests = new Map();
  const abort = () => close(signal.reason);

  function close(reason = new DOMException("Workbook closed", "AbortError")) {
    if (failure) return;
    failure = reason;
    worker.terminate();
    signal.removeEventListener("abort", abort);
    for (const request of requests.values()) {
      clearTimeout(request.timer);
      request.reject(reason);
    }
    requests.clear();
  }
  function call(operation, input, transfers = []) {
    if (failure) return Promise.reject(failure);
    const id = ++sequence;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => close(new Error("The workbook operation timed out.")), 30_000);
      requests.set(id, { resolve, reject, timer });
      try { worker.postMessage({ id, operation, input }, transfers); }
      catch (error) { close(error); }
    });
  }
  worker.onmessage = ({ data }) => {
    const pending = requests.get(data?.id);
    if (!pending) return;
    requests.delete(data.id);
    clearTimeout(pending.timer);
    if (data.error) pending.reject(new Error(data.error));
    else pending.resolve(data.output);
  };
  worker.onerror = (event) => {
    event.preventDefault();
    close(new Error("The workbook engine stopped."));
  };
  worker.onmessageerror = () => close(new Error("The workbook engine returned an incomplete result."));
  signal.addEventListener("abort", abort, { once: true });
  try {
    const description = await call("open", { wasm, bytes }, [wasm, bytes]);
    return { ...description, call, close };
  } catch (error) {
    close(error);
    throw error;
  }
}
