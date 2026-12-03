import { MAX_OFFICE_BYTES } from "../../../crates/taomni-plugin-api/frontend/taofficeLimits.ts";
import { parseDrawio } from "../../../crates/taomni-plugin-api/frontend/drawio/drawioCodec";

export function encodeDrawio(xml) {
  const bytes = new TextEncoder().encode(xml);
  if (bytes.byteLength > MAX_OFFICE_BYTES) throw new Error("The draw.io file exceeds 512 MiB.");
  parseDrawio(xml, MAX_OFFICE_BYTES);
  return bytes;
}
