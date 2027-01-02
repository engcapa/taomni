// A notification only requests another read. The cursor belongs to the
// authorized events page or snapshot and is never copied from the notice.
import type { OrchestrationUiState } from "./orchestrationStore";
import { sequence } from "./taskDecisionEvents";

type State = Pick<OrchestrationUiState, "connected" | "loading" | "subscriptionId" | "windowLabel"
  | "generation" | "watermarkSeq" | "capabilities">;
export type EventHint = { generation?: string; seq?: string; resync?: boolean };
type Read = { generation: string; subscriptionId: string; windowLabel: string; through?: string };

function notice(hint: EventHint, state: State): EventHint {
  return {
    generation: typeof hint.generation === "string" && hint.generation ? hint.generation : state.generation,
    seq: sequence(hint.seq) ? hint.seq : undefined,
    resync: hint.resync === true,
  };
}

function merge(previous: EventHint | undefined, hint: EventHint) {
  if (!previous || previous.generation !== hint.generation || hint.resync) return hint;
  if (previous.resync || !previous.seq) return previous;
  return !hint.seq || BigInt(hint.seq) > BigInt(previous.seq) ? hint : previous;
}

function belongs(read: Read, state: State) {
  return read.generation === state.generation && read.subscriptionId === state.subscriptionId
    && read.windowLabel === state.windowLabel;
}

export function createEventCatchup() {
  let active: Read | undefined;
  let pendingWindow: string | undefined;
  let pending: EventHint | undefined;
  let replacement: EventHint | undefined;

  function reset() {
    active = undefined;
    pendingWindow = undefined;
    pending = undefined;
    replacement = undefined;
  }

  function begin(state: State, hint?: EventHint): Read | "refresh" | undefined {
    const signal = hint && notice(hint, state);
    const changed = !!signal?.generation && !!state.generation && state.generation !== signal.generation;
    if (state.loading) {
      // The previous and new subscriptions can both publish while the
      // snapshot is in flight. Keep their sequence numbers separate.
      if (signal) {
        if (state.subscriptionId) pendingWindow = state.windowLabel;
        if (changed) replacement = merge(replacement, signal);
        else pending = merge(pending, signal);
      }
      return;
    }
    if (signal?.resync || changed) return "refresh";
    if (!state.connected || !state.generation || !state.subscriptionId) return;
    if (signal && (!state.capabilities.includes("run.plan") ||
      (signal.seq && sequence(state.watermarkSeq) && BigInt(signal.seq) <= BigInt(state.watermarkSeq)))) return;
    if (active && belongs(active, state)) {
      // Ignore periodic probes and duplicates of the read already sent.
      if (signal && (!signal.seq || !active.through || BigInt(signal.seq) > BigInt(active.through))) {
        pending = merge(pending, signal);
      }
      return;
    }
    reset();
    active = {
      subscriptionId: state.subscriptionId, generation: state.generation, windowLabel: state.windowLabel,
      through: signal?.seq,
    };
    return active;
  }

  function current(read: Read, state: State) {
    return read === active && state.connected && !state.loading && belongs(read, state);
  }

  function finish(state: State, read?: Read) {
    if (read !== active) return;
    const window = pendingWindow;
    const queued = pending;
    const next = replacement;
    reset();
    if (!state.connected || state.loading || !state.subscriptionId || (read && !belongs(read, state))) return;
    if (window && window !== state.windowLabel) return;
    if (next) return next;
    if (!queued?.generation || queued.generation === state.generation) return queued;
  }

  return { begin, current, finish, reset };
}
