import { orchestrationRequest, type OrchestrationSubscriptionSnapshot } from "../lib/orchestration/ipc";
import { isSlotLimit, readSlotReview, sameSlotReview, slotReceipt, type SlotReview } from "../lib/orchestration/slotReview";
import { useVaultStore } from "./vaultStore";

export interface SlotLimitActions {
  slotReview: SlotReview | null;
  pendingSlotRequest: string | null;
  slotReceiptSeq: string | null;
  updateMaxSlots: (slots: number, original?: SlotReview) => Promise<boolean>;
}

interface Scope extends SlotLimitActions {
  generation: string;
  connected: boolean;
  windowLabel: string;
  maxConcurrentSlots: number;
  settingsOpen: boolean;
  watermarkSeq: string;
}

export function slotSnapshot(snap: OrchestrationSubscriptionSnapshot, previous: Scope) {
  const review = snap.windowLabel === "main"
    ? readSlotReview(snap.settings.slotReview, snap.generation, snap.settings.maxConcurrentSlots)
    : null;
  const prior = previous.slotReview;
  // Do not advance the shared event cursor on a private reply. An earlier
  // read can still deliver other changes without undoing our acknowledged edit.
  if (review && prior && previous.slotReceiptSeq && review.generation === prior.generation
    && review.vaultEpoch === prior.vaultEpoch && review.writer === prior.writer
    && BigInt(snap.watermarkSeq) < BigInt(previous.slotReceiptSeq)
    && BigInt(review.revision) < BigInt(prior.revision)) {
    return { maxConcurrentSlots: prior.maxConcurrentSlots, slotReview: prior, slotReceiptSeq: previous.slotReceiptSeq };
  }
  return { maxConcurrentSlots: snap.settings.maxConcurrentSlots, slotReview: review, slotReceiptSeq: null };
}

function hasScope(context: Scope, expected: SlotReview, securityEpoch: number) {
  const vault = useVaultStore.getState();
  return vault.securityEpoch === securityEpoch && vault.state !== "locked" && !vault.transitionPending
    && !vault.requiresUnlock && context.connected && context.windowLabel === "main"
    && context.generation === expected.generation;
}

export function slotLimitActions(
  set: (patch: Partial<Scope>) => void,
  get: () => Scope,
): SlotLimitActions {
  return {
    slotReview: null,
    slotReceiptSeq: null,
    pendingSlotRequest: null,
    updateMaxSlots: async (slots, original) => {
      const state = get();
      const epoch = useVaultStore.getState().securityEpoch;
      const review = readSlotReview(original ?? state.slotReview, state.generation, state.maxConcurrentSlots);
      if (!review || !isSlotLimit(slots) || !hasScope(state, review, epoch)
        || !sameSlotReview(review, state.slotReview) || state.pendingSlotRequest) return false;
      const requestId = "settings-update-" + crypto.randomUUID();
      set({ pendingSlotRequest: requestId });
      try {
        const response = await orchestrationRequest("settings.update", {
          maxConcurrentSlots: slots, expected: review,
        }, requestId);
        const current = get();
        if (current.pendingSlotRequest !== requestId || !hasScope(current, review, epoch)) return false;
        const saved = slotReceipt(response, requestId, review, slots);
        // A settings.updated event can refresh this window before the IPC reply.
        // Accept exactly that new review or the original, never a later edit.
        if (!saved || !response.seq || (!sameSlotReview(current.slotReview, review)
          && !sameSlotReview(current.slotReview, saved))) return false;
        if (sameSlotReview(current.slotReview, review) && BigInt(current.watermarkSeq) >= BigInt(response.seq)) {
          return false;
        }
        set({ maxConcurrentSlots: slots, slotReview: saved, slotReceiptSeq: response.seq, pendingSlotRequest: null, settingsOpen: false });
        return true;
      } catch {
        return false;
      } finally {
        if (get().pendingSlotRequest === requestId) set({ pendingSlotRequest: null });
      }
    },
  };
}
