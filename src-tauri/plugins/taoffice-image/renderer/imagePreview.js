import { MAX_OFFICE_BYTES } from "../../../crates/taomni-plugin-api/frontend/taofficeLimits.ts";
import { decodeHeif } from "./heif.js";
import { decodePsd } from "./psd.js";
import { decodeRaw } from "./raw.js";

const decoders = new Map([
  ["heic", decodeHeif], ["heif", decodeHeif], ["psd", decodePsd],
  ["cr2", decodeRaw], ["nef", decodeRaw], ["arw", decodeRaw], ["dng", decodeRaw],
]);

export async function readImagePreview(source, signal) {
  const extension = source.extension.toLowerCase();
  const decode = decoders.get(extension);
  if (!decode) throw new Error("unsupported");
  const file = await source.read();
  signal.throwIfAborted();
  if (!file.size) throw new Error("empty");
  if (file.size > MAX_OFFICE_BYTES) throw new Error("size");
  const bytes = new Uint8Array(await file.arrayBuffer());
  signal.throwIfAborted();
  const preview = await decode(bytes, signal);
  signal.throwIfAborted();
  const origin = extension === "heic" || extension === "heif" ? "heif" : "embedded";
  return { origin, ...preview };
}
