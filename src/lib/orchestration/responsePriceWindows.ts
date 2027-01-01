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

const MAX_RATE = 1_000_000_000n;
const MAX_TOTAL = 0xffff_ffffn;
const MAX_OUTPUT = 65536n;
type Projection = { referenceNanoUsd?: string; referenceWindows?: ReferenceWindow[] };

// A token belongs to one request and one price window. Each subtotal
// therefore needs its own whole tokens, even when the total alone fits.
// This is a necessary bound, not a reconstruction of the original rates.
export function fitsResponseUsage(price: Projection, requests: number, input: number, output: number) {
  const { referenceNanoUsd: amount, referenceWindows: parts } = price;
  if (!validNano(amount) || !Number.isSafeInteger(requests) || requests < 1 || requests > 16
    || !Number.isSafeInteger(input) || input < 0 || !Number.isSafeInteger(output) || output < 0
    || BigInt(output) > BigInt(requests) * MAX_OUTPUT) return false;
  const tokens = BigInt(input) + BigInt(output);
  // The meter checks input + output as one u32 per Responses request.
  if (tokens > BigInt(requests) * MAX_TOTAL || BigInt(amount) > tokens * MAX_RATE) return false;
  if (!Object.hasOwn(price, "referenceWindows")) return true;
  if (!parts || !validWindows(parts, requests, amount)) return false;
  let required = 0n;
  let requiredInput = 0n;
  for (const part of parts) {
    const minimum = (BigInt(part.referenceNanoUsd) + MAX_RATE - 1n) / MAX_RATE;
    const count = BigInt(part.requests);
    if (minimum > count * MAX_TOTAL) return false;
    required += minimum;
    // Spare output allowance on a different request cannot pay this part.
    const outputCap = count * MAX_OUTPUT;
    if (minimum > outputCap) requiredInput += minimum - outputCap;
  }
  return required <= tokens && requiredInput <= BigInt(input);
}
