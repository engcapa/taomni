import type { OrchestrationResponse } from "./ipc";

export interface SlotReview {
  generation: string;
  writer: string;
  vaultEpoch: string;
  revision: string;
  maxConcurrentSlots: number;
}

const row = (value: unknown): value is Record<string, unknown> =>
  !!value && typeof value === "object" && !Array.isArray(value);

function counter(value: unknown, max: bigint): value is string {
  return typeof value === "string" && /^(0|[1-9][0-9]{0,19})$/.test(value) && BigInt(value) <= max;
}

export function isSlotLimit(value: unknown): value is number {
  return typeof value === "number" && Number.isInteger(value) && value >= 1 && value <= 16;
}

export function readSlotReview(source: unknown, generation: string, slots: number): SlotReview | null {
  if (!row(source) || !generation || source.generation !== generation || Object.keys(source).length !== 5
    || !isSlotLimit(slots) || source.maxConcurrentSlots !== slots
    || typeof source.writer !== "string" || !/^inst-[0-9a-f]{32}$/.test(source.writer)
    || !counter(source.revision, 9223372036854775807n)
    || !counter(source.vaultEpoch, 18446744073709551615n) || source.vaultEpoch === "0") return null;
  return {
    generation, writer: source.writer, vaultEpoch: source.vaultEpoch,
    revision: source.revision, maxConcurrentSlots: slots,
  };
}

export function sameSlotReview(a: SlotReview | null, b: SlotReview | null): boolean {
  return !!a && !!b && a.generation === b.generation && a.writer === b.writer && a.vaultEpoch === b.vaultEpoch
    && a.revision === b.revision && a.maxConcurrentSlots === b.maxConcurrentSlots;
}

export function slotReceipt(
  response: OrchestrationResponse, id: string, expected: SlotReview, slots: number,
): SlotReview | null {
  const result = response?.result;
  if (response?.ok !== true || response.requestId !== id || response.error !== undefined
    || !counter(response.seq, 18446744073709551615n) || response.seq === "0"
    || !row(result) || Object.keys(result).length !== 2 || result.maxConcurrentSlots !== slots) return null;
  const next = readSlotReview(result.slotReview, expected.generation, slots);
  if (!next || next.writer !== expected.writer || next.vaultEpoch !== expected.vaultEpoch
    || BigInt(next.revision) <= BigInt(expected.revision)) return null;
  return next;
}
