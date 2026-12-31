import type { StubState } from "./orchestrationSeed";
import { isSlotLimit, readSlotReview, sameSlotReview, type SlotReview } from "../../lib/orchestration/slotReview";

export function stubSlotReview(state: Pick<StubState, "generation" | "maxConcurrentSlots" | "slotRevision">): SlotReview {
  return {
    generation: state.generation,
    writer: "inst-" + "a".repeat(32),
    vaultEpoch: "1",
    revision: String(state.slotRevision ?? 0),
    maxConcurrentSlots: state.maxConcurrentSlots,
  };
}

export function updateStubSlots(state: StubState, params: Record<string, unknown>, requestId: string) {
  const expected = readSlotReview(params.expected, state.generation, state.maxConcurrentSlots);
  if (new URLSearchParams(window.location.search).get("fleetFixture") === "slot-review"
    && !state.slotConflictDone && expected) {
    // Simulate a separate authorized update between opening and saving.
    state.maxConcurrentSlots = 5;
    state.slotRevision = state.seq;
    state.slotConflictDone = true;
  }
  if (!isSlotLimit(params.maxConcurrentSlots) || !sameSlotReview(expected, stubSlotReview(state))) {
    return { ok: false, requestId, error: {
      code: "STALE_REVISION", retryable: false, messageKey: "orch.error.staleRevision",
    } };
  }
  state.maxConcurrentSlots = params.maxConcurrentSlots;
  state.slotRevision = state.seq;
  return {
    ok: true, requestId, seq: String(state.seq),
    result: { maxConcurrentSlots: state.maxConcurrentSlots, slotReview: stubSlotReview(state) },
  };
}
