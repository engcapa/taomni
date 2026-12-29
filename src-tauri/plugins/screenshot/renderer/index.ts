import { createWorker } from "tesseract.js";
export const recorderEntry = "recorder.js";

export interface OfflineOcrResult { text: string; tsv: string; langs: string; }

const bundled = "bundled:eng+chi_sim";
const header = "data:image/png;base64,";
const maxBytes = 4 * 1024 * 1024;

/** The private entry accepts only the opaque RGB PNG emitted by Core, in
 * the packaged application. Never let the OCR loader resolve an image URL. */
function checkPrivateInput(image: string, base: string) {
  const page = new URL(globalThis.location.href);
  const origin = `${page.protocol}//${page.host}`;
  if (!["tauri://localhost", "http://tauri.localhost", "https://tauri.localhost"].includes(origin)
    || page.username || page.password
    || base !== `${origin}/__taomni_plugins__/screenshot/0.1.6/frontend/screenshot-ocr/`
    || !image.startsWith(header)) throw new Error("Private OCR requires the installed renderer");
  const data = image.slice(header.length);
  const n = (data.length / 4) * 3 - (data.endsWith("==") ? 2 : data.endsWith("=") ? 1 : 0);
  if (data.length % 4 || n < 45 || n > maxBytes || !/^[A-Za-z0-9+/]+={0,2}$/.test(data)) {
    throw new Error("Invalid private image");
  }
  const bytes = Uint8Array.from(atob(data.slice(0, 44)), (c) => c.charCodeAt(0));
  const view = new DataView(bytes.buffer);
  const width = view.getUint32(16);
  const height = view.getUint32(20);
  if (view.getUint32(0) !== 0x89504e47 || view.getUint32(4) !== 0x0d0a1a0a
    || view.getUint32(8) !== 13 || view.getUint32(12) !== 0x49484452
    || !width || !height || width > 3072 || height > 3072 || width * height > 4194304
    || bytes[24] !== 8 || bytes[25] !== 2 || bytes[26] || bytes[27] || bytes[28]) {
    throw new Error("Invalid private image");
  }
}

/** A worker belongs to one operation. An interrupted initialization is
 * terminated as soon as the worker becomes available, before it sees pixels. */
async function recognize(image: string, base: string, signal?: AbortSignal): Promise<OfflineOcrResult> {
  if (signal?.aborted) throw new Error("OCR cancelled");
  let worker: Awaited<ReturnType<typeof createWorker>> | undefined;
  let expired = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let cancel: (() => void) | undefined;
  const stop = new Promise<never>((_, reject) => {
    cancel = () => { expired = true; reject(new Error("OCR cancelled")); };
    signal?.addEventListener("abort", cancel, { once: true });
    timer = setTimeout(() => { expired = true; reject(new Error("OCR timed out")); }, 90_000);
  });
  const task = (async () => {
    const initialized = await createWorker(["eng", "chi_sim"], 1, {
      workerPath: `${base}worker.min.js`, corePath: base,
      langPath: base.replace(/\/$/, ""), workerBlobURL: false,
      cacheMethod: "none", gzip: true,
    });
    if (expired) {
      await initialized.terminate();
      throw new Error("OCR stopped");
    }
    worker = initialized;
    const { data } = await worker.recognize(image, {}, { text: true, tsv: !signal });
    if (expired) throw new Error("OCR stopped");
    return { text: data.text, tsv: data.tsv ?? "", langs: bundled };
  })();
  try {
    return await Promise.race([task, stop]);
  } finally {
    clearTimeout(timer);
    if (cancel) signal?.removeEventListener("abort", cancel);
    if (worker) await worker.terminate();
  }
}

export function recognizeOffline(image: string, base: string): Promise<OfflineOcrResult> {
  return recognize(image, base);
}

export async function recognizePrivate(image: string, base: string, signal: AbortSignal): Promise<string> {
  if (!(signal instanceof AbortSignal)) throw new Error("Missing cancellation");
  checkPrivateInput(image, base);
  const result = await recognize(image, base, signal);
  if (signal.aborted || typeof result.text !== "string") throw new Error("Private OCR unavailable");
  return result.text;
}
