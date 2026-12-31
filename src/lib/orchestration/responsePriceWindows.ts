import { validNano } from "./nanoUsd";
import { fields } from "./workerOperation";

export type ReferenceWindow = {
  requests: number;
  referenceNanoUsd: string;
  afterUnusedRefresh?: true;
  afterIssuerChange?: true;
};

// Only used price windows are projected. An unused refresh and a
// single transfer may precede the same group. Neither adds a price row.
export function validWindows(parts: ReferenceWindow[] | undefined, requests: number, nano?: string) {
  if (!validNano(nano) || !Number.isSafeInteger(requests) || requests < 2 || requests > 16
    || !Array.isArray(parts) || parts.length < 2 || parts.length > requests) return false;
  let covered = 0;
  let total = 0n;
  let transferred = false;
  for (const part of parts) {
    if (!part) return false;
    const skipped = Object.hasOwn(part, "afterUnusedRefresh");
    const changed = Object.hasOwn(part, "afterIssuerChange");
    if ((!covered && (skipped || changed)) || (skipped && part.afterUnusedRefresh !== true)
      || (changed && (transferred || part.afterIssuerChange !== true))
      || !fields(part, 2 + Number(skipped) + Number(changed))
      || !Number.isSafeInteger(part.requests) || part.requests < 1 || part.requests > requests - covered
      || !validNano(part.referenceNanoUsd)) return false;
    transferred ||= changed;
    covered += part.requests;
    total += BigInt(part.referenceNanoUsd);
  }
  return covered === requests && total === BigInt(nano);
}
