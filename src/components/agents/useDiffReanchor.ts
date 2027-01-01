import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { orchestrationRequest, type OrchestrationTask } from "../../lib/orchestration/ipc";
import {
  acceptedReview, canReanchor, reviewChange, reviewedChange, type Range, type Review, type ReviewNote,
} from "../../lib/orchestration/reanchor";
import { useOrchestrationStore as fleet, type OrchestrationUiState } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { useObservedOwner } from "./useObservedOwner";

function authority(state: OrchestrationUiState, taskId: string) {
  const user = vault.getState();
  if (document.hidden || !state.connected || !state.generation || !state.subscriptionId
    || state.selectedTaskId !== taskId || state.windowLabel !== "main" || state.page !== "feed"
    || state.settingsOpen || state.newRunOpen || user.requiresUnlock || user.transitionPending
    || (user.state !== "unlocked" && user.state !== "empty")
    || !state.capabilities.includes("diff-review") || !state.capabilities.includes("plan-review")) return null;
  const tasks = state.tasks.filter((row) => row.id === taskId);
  const task = tasks[0];
  if (tasks.length !== 1 || !task.review) return null;
  const runs = state.runs.filter((run) => run.id === task.runId);
  if (runs.length !== 1 || (runs[0].state !== "active" && runs[0].state !== "settled")) return null;
  const review = task.review;
  return JSON.stringify([state.generation, user.state, user.securityEpoch, state.capabilities.includes("diff.reanchor"),
    taskId, task.revision, task.state, task.activeDispatchId, task.runId, runs[0].state, runs[0].projectId,
    review.id, review.path, review.oldPath, review.baseBlob, review.reviewedBlob]);
}

type Choice = { binding: string; id: string };
type Receipt = { owner: string; subscription: string; outcome: "resolved" | "saved" | "unknown" };

export function useDiffReanchor(task: OrchestrationTask, review: Review, enabled: boolean) {
  const notes = fleet((s) => s.annotations);
  const capable = fleet((s) => s.capabilities.includes("diff.reanchor"));
  const owner = useObservedOwner(task.id, authority);
  // Preserve the principal through our own readback. Until then, changing
  // subscription or replacing either half of the displayed pair revokes it.
  const session = useObservedOwner(task.id, useCallback((s: OrchestrationUiState, id: string) => {
    if (s.loading || s.annotations !== notes || s.tasks.find((row) => row.id === id)?.review !== review) return null;
    const scope = authority(s, id);
    return scope && JSON.stringify([scope, s.subscriptionId]);
  }, [notes, review]));
  const [selection, select] = useState<Choice>();
  const [receipt, announce] = useState<Receipt>();
  const [waiting, setWaiting] = useState<string>();
  const active = useRef<{ timer: number } | null>(null);
  const alive = useRef(false);
  const status = useRef<HTMLParagraphElement>(null);
  const visible = enabled && !!session.binding;
  const outcome = visible && receipt?.owner === owner.binding && receipt?.subscription === fleet.getState().subscriptionId
    ? receipt?.outcome : undefined;
  const blocked = !!waiting || outcome === "unknown";
  const editable = visible && capable && !blocked;
  const editing = visible && capable && selection?.binding === session.binding ? selection?.id : undefined;
  useLayoutEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      if (active.current) window.clearTimeout(active.current.timer);
      active.current = null;
    };
  }, []);
  useLayoutEffect(() => {
    if (selection && !editing) select(undefined);
    if (receipt && !outcome) announce(undefined);
  }, [selection, editing, receipt, outcome]);
  useLayoutEffect(() => {
    if (outcome && document.activeElement === document.body) status.current?.focus({ preventScroll: true });
  }, [outcome, receipt]);

  function current(note: ReviewNote) {
    if (!editable || !alive.current || active.current || !owner.current() || !session.current() || note.taskId !== task.id) return false;
    const matches = fleet.getState().annotations.filter((item) => item.id === note.id);
    return matches.length === 1 && matches[0] === note;
  }

  function open(note: ReviewNote) {
    if (editing || !session.binding || !current(note) || !canReanchor(note, review)) return;
    announce(undefined);
    select({ id: note.id, binding: session.binding });
  }

  async function submit(note: ReviewNote, range?: Range) {
    if (!current(note) || !owner.binding || (range ? editing !== note.id : !!editing)) return;
    const change = reviewChange(fleet.getState().generation, note, review, range);
    if (!change || (change.draftId && notes.some((item) => item.id === change.draftId))) return;
    const flight = { timer: 0 };
    const finish = (result?: Receipt["outcome"]) => {
      if (active.current !== flight) return;
      active.current = null;
      window.clearTimeout(flight.timer);
      setWaiting(undefined);
      select(undefined);
      const state = fleet.getState();
      if (result && owner.binding && owner.current() && state.subscriptionId && !state.loading) {
        announce({ outcome: result, owner: owner.binding, subscription: state.subscriptionId });
      }
    };
    active.current = flight;
    setWaiting(note.id);
    announce(undefined);
    const id = "review-change-" + crypto.randomUUID();
    flight.timer = window.setTimeout(() => finish(session.current() ? "unknown" : undefined), 60_000);
    try {
      const reply = await orchestrationRequest<{ taskId: string }>(change.command, change.params, id);
      if (active.current !== flight || !session.current()) return finish();
      if (!acceptedReview(reply, id, task.id)) return finish("unknown");
      await fleet.getState().refresh();
      if (active.current !== flight || !owner.current()) return finish();
      const confirmed = reviewedChange(fleet.getState().annotations, note, review, change.draftId, range);
      finish(confirmed ? (range ? "saved" : "resolved") : "unknown");
    } catch {
      finish(session.current() ? "unknown" : undefined);
    }
  }

  return {
    visible, capable, editing, blocked, waiting, outcome, status, open, cancel: () => select(undefined), submit,
  };
}
