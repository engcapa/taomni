import { DRAWIO_MAX_BYTES, parseDrawio } from "../../../crates/taomni-plugin-api/frontend/drawio/drawioCodec";

export function encodeDrawio(xml) {
  const bytes = new TextEncoder().encode(xml);
  if (bytes.byteLength > DRAWIO_MAX_BYTES) throw new Error("The draw.io file exceeds 20 MiB.");
  parseDrawio(xml);
  return bytes;
}
