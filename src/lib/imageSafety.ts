import { sanitizeImageSvg } from "../../src-tauri/crates/taomni-plugin-api/frontend/drawio/svgImage";

export { sanitizeImageSvg };

const IMAGE_MIME_TYPES = new Set([
  "image/png", "image/jpeg", "image/gif", "image/webp", "image/bmp", "image/svg+xml",
  "image/avif", "image/x-icon", "image/vnd.microsoft.icon",
]);

/** One offline, image-only policy for Explorer and the full viewer. Callers own their size limit. */
export function safeImageBlob(bytes: readonly number[] | Uint8Array, mime: string, maxBytes: number): Blob {
  const contentType = mime.toLowerCase().split(";")[0].trim();
  if (!IMAGE_MIME_TYPES.has(contentType)) throw new Error("Unsupported image format");
  if (bytes.length > maxBytes) throw new Error(`too_large: image exceeds ${maxBytes / 1024 / 1024} MiB`);
  const data = new Uint8Array(bytes);
  if (contentType !== "image/svg+xml") return new Blob([data], { type: contentType });
  return new Blob([sanitizeImageSvg(new TextDecoder().decode(data))], { type: contentType });
}
