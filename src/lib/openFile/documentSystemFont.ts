import { readSystemFont, type DocumentFontStyle } from "../ipc/application";

const CACHE_BYTES = 32 * 1024 * 1024;
const CACHE_ENTRIES = 8;
const CACHE_TTL_MS = 5 * 60 * 1000;

interface CachedFont {
  bytes: ArrayBuffer;
  expiresAt: number;
}

const cached = new Map<string, CachedFont>();
const pending = new Map<string, Promise<ArrayBuffer>>();
let retainedBytes = 0;

function removeFont(key: string) {
  const entry = cached.get(key);
  if (!entry) return;
  cached.delete(key);
  retainedBytes -= entry.bytes.byteLength;
}

function rememberFont(key: string, bytes: ArrayBuffer) {
  if (!bytes.byteLength || bytes.byteLength > CACHE_BYTES) return;
  while (cached.size >= CACHE_ENTRIES || retainedBytes + bytes.byteLength > CACHE_BYTES) {
    const oldest = cached.keys().next().value;
    if (oldest === undefined) break;
    removeFont(oldest);
  }
  cached.set(key, { bytes, expiresAt: Date.now() + CACHE_TTL_MS });
  retainedBytes += bytes.byteLength;
}

export async function readDocumentSystemFont(family: string, style: DocumentFontStyle = "regular"): Promise<ArrayBuffer> {
  const key = `${style}:${family}`;
  const entry = cached.get(key);
  if (entry && entry.expiresAt > Date.now()) {
    cached.delete(key);
    cached.set(key, entry);
    return entry.bytes.slice(0);
  }
  removeFont(key);

  let request = pending.get(key);
  if (!request) {
    request = readSystemFont(family, style).then((bytes) => {
      rememberFont(key, bytes);
      return bytes;
    }).finally(() => pending.delete(key));
    pending.set(key, request);
  }
  // Each isolated editor transfers its own buffer into the iframe.
  return (await request).slice(0);
}
