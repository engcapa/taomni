import type { OrchestrationResponse } from "./ipc";

// A completed operation with no transport-level continuation. Core sends
// a decimal u64 sequence. Older responses may omit the sequence entirely.
export function singleResult<T>(reply: OrchestrationResponse<T>, id: string): boolean {
  if (!reply || reply.ok !== true || reply.requestId !== id || reply.result == null) return false;
  const sequenced = Object.hasOwn(reply, "seq");
  return Object.keys(reply).length === (sequenced ? 4 : 3)
    && (!sequenced || (typeof reply.seq === "string" && /^(0|[1-9][0-9]{0,19})$/.test(reply.seq)
      && BigInt(reply.seq) <= 18446744073709551615n));
}
