import { validNano } from "./nanoUsd";
import { fields } from "./workerOperation";

export type ReferenceWindow = {
  requests: number;
  referenceNanoUsd: string;
  afterUnusedRefresh?: true;
  afterIssuerChange?: true;
  issuerChanges?: number;
};

// One transfer retains its original marker. Two or three use counts at
// the next used window. More than one at the same point requires an
// unused edition in between. The two wire formats cannot be combined.
export function validWindows(parts: ReferenceWindow[] | undefined, requests: number, nano?: string) {
  if (!validNano(nano) || !Number.isSafeInteger(requests) || requests < 2 || requests > 16
    || !Array.isArray(parts) || parts.length < 2 || parts.length > requests) return false;
  let covered = 0;
  let total = 0n;
  let transferred = false;
  let changes = 0;
  for (const part of parts) {
    if (!part) return false;
    const skipped = Object.hasOwn(part, "afterUnusedRefresh");
    const changed = Object.hasOwn(part, "afterIssuerChange");
    const counted = Object.hasOwn(part, "issuerChanges");
    if (counted) {
      const n = part.issuerChanges;
      if (typeof n !== "number" || !Number.isInteger(n) || n < 1 || n > 3 || (n > 1 && !skipped)) return false;
      changes += n;
    }
    if ((!covered && (skipped || changed || counted)) || (skipped && part.afterUnusedRefresh !== true)
      || (changed && (transferred || part.afterIssuerChange !== true))
      || changes > 3 || (changes > 0 && (transferred || changed))
      || !fields(part, 2 + Number(skipped) + Number(changed) + Number(counted))
      || !Number.isSafeInteger(part.requests) || part.requests < 1 || part.requests > requests - covered
      || !validNano(part.referenceNanoUsd)) return false;
    transferred ||= changed;
    covered += part.requests;
    total += BigInt(part.referenceNanoUsd);
  }
  return changes !== 1 && covered === requests && total === BigInt(nano);
}
