import type { PtyFrame, PtyTarget } from "../../lib/orchestration/ptyReview";
import { useOrchestrationStore as fleet, type OrchestrationUiState } from "../../stores/orchestrationStore";

// The supervisor drains the master before publishing the exit. Subsequent
// reads can issue fresh tickets, but cannot restart input or change output.
// Never retain the ticket, prompt, screen or tail here.
const evidence = new Map<string, {
  generation: string;
  taskId: string;
  dispatchId: string;
  writtenCount: number;
  digest?: Uint8Array;
  reported: boolean;
}>();
let stop: (() => void) | undefined;

function key({ generation, taskId, dispatchId }: PtyTarget) {
  return JSON.stringify([generation, taskId, dispatchId]);
}

function discardRetired(state: OrchestrationUiState, previous: OrchestrationUiState) {
  // Losing a selection, permission or subscription retires the displayed
  // frame, not the dispatch. Prune against a completed main-window refresh.
  const refreshed = previous.loading && !state.loading && state.connected && state.windowLabel === "main"
    && state.subscriptionId && state.tasks !== previous.tasks;
  if (!refreshed && state.generation === previous.generation) return;
  for (const [id, prior] of evidence) {
    if (state.generation !== prior.generation || (refreshed && !state.tasks.some((task) =>
      task.id === prior.taskId && task.activeDispatchId === prior.dispatchId
      && task.dispatchState === "active"))) evidence.delete(id);
  }
  if (!evidence.size) {
    stop?.();
    stop = undefined;
  }
}

export async function finalScreen(view: PtyFrame) {
  const grid = view.viewport;
  const value = JSON.stringify([
    view.agentId, view.version, view.peerRef, view.maxInputs, view.exitCode, view.writtenCount, view.written,
    view.bytes, view.hints, view.shellHint?.ordinal, view.shellHint?.phase, view.truncated, view.text,
    grid && [grid.rows, grid.columns, grid.cursorRow, grid.cursorColumn, grid.cursorVisible, grid.alternate],
  ]);
  return new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(value)));
}

// A confirmed write is irreversible, even when the panel is unmounted.
// Only record a verified frame or a matching write receipt from this owner.
export function recordProgress(target: PtyTarget, writtenCount: number, digest?: Uint8Array) {
  const id = key(target);
  const prior = evidence.get(id);
  if (prior && (prior.reported || writtenCount < prior.writtenCount)) return false;
  const final = prior?.digest;
  if (final) return !!digest && digest.length === final.length && digest.every((byte, index) => byte === final[index]);
  if (digest || writtenCount > 0) {
    const { generation, taskId, dispatchId } = target;
    evidence.set(id, { generation, taskId, dispatchId, writtenCount, digest, reported: false });
    stop ??= fleet.subscribe(discardRetired);
  }
  return true;
}

export function markReported(target: PtyTarget) {
  const prior = evidence.get(key(target));
  if (prior) prior.reported = true;
}

export function reported(target: PtyTarget) {
  return evidence.get(key(target))?.reported === true;
}
