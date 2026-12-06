import { readSystemFont } from "../ipc/application";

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

function removeFont(family: string) {
  const entry = cached.get(family);
  if (!entry) return;
  cached.delete(family);
  retainedBytes -= entry.bytes.byteLength;
}

function rememberFont(family: string, bytes: ArrayBuffer) {
  if (!bytes.byteLength || bytes.byteLength > CACHE_BYTES) return;
  while (cached.size >= CACHE_ENTRIES || retainedBytes + bytes.byteLength > CACHE_BYTES) {
    const oldest = cached.keys().next().value;
    if (oldest === undefined) break;
    removeFont(oldest);
  }
  cached.set(family, { bytes, expiresAt: Date.now() + CACHE_TTL_MS });
  retainedBytes += bytes.byteLength;
}

export async function readDocumentSystemFont(family: string): Promise<ArrayBuffer> {
  const entry = cached.get(family);
  if (entry && entry.expiresAt > Date.now()) {
    cached.delete(family);
    cached.set(family, entry);
    return entry.bytes.slice(0);
  }
  removeFont(family);

  let request = pending.get(family);
  if (!request) {
    request = readSystemFont(family).then((bytes) => {
      rememberFont(family, bytes);
      return bytes;
    }).finally(() => pending.delete(family));
    pending.set(family, request);
  }
  // Each isolated editor transfers its own buffer into the iframe.
  return (await request).slice(0);
}
