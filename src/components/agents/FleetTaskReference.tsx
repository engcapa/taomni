import { useCallback, useId, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { useT } from "../../lib/i18n";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { copyCapability, copyLifetime, copyReviewedId, copyTarget,
  type CopyResult, type TaskReference } from "../../lib/orchestration/taskReference";
import { useOrchestrationStore as fleet, type OrchestrationUiState } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";
import { useObservedOwner } from "./useObservedOwner";

// The system destination is shared. Keep the in-flight guard even if the
// original detail closes. No clipboard content or task identity lives here.
let writing = false;
const listeners = new Set<() => void>();
const subscribe = (fn: () => void) => { listeners.add(fn); return () => { listeners.delete(fn); }; };
function markWriting(value: boolean) {
  writing = value;
  listeners.forEach((notify) => notify());
}

function owner(s: OrchestrationUiState, task: OrchestrationTask) {
  const v = vault.getState();
  if (document.hidden || !s.connected || s.error || s.loading || !s.subscriptionId || !s.generation
    || s.page !== "feed" || s.selectedTaskId !== task.id || s.windowLabel !== "main"
    || s.newRunOpen || s.settingsOpen || !s.capabilities.includes(copyCapability)
    || v.state !== "unlocked" || v.requiresUnlock || v.transitionPending) return null;
  const rows = s.tasks.filter((row) => row.id === task.id);
  const runs = s.runs.filter((row) => row.id === task.runId);
  if (rows.length !== 1 || runs.length !== 1 || !["active", "settled"].includes(runs[0].state)) return null;
  const ref = copyTarget(task, s.generation, s.subscriptionId);
  const actual = copyTarget(rows[0], s.generation, s.subscriptionId);
  if (!ref || JSON.stringify(actual) !== JSON.stringify(ref)) return null;
  return JSON.stringify([v.securityEpoch, runs[0].createdAtMs, runs[0].state, task.id, ref]);
}

export function FleetTaskReference({ task }: { task: OrchestrationTask }) {
  const resolve = useCallback((s: OrchestrationUiState) => owner(s, task), [task]);
  const authority = useObservedOwner(task.id, resolve);
  return authority.binding && <Control key={authority.binding} task={task} current={authority.current} />;
}

const resultLabels = {
  expired: "orchestration.taskCopyExpired",
  written: "orchestration.taskCopyWritten",
  unknown: "orchestration.taskCopyUnknown",
} as const;

interface Review { target: TaskReference; at: number }

function Control({ task, current }: { task: OrchestrationTask; current(): boolean }) {
  const t = useT();
  const description = useId();
  const [review, setReview] = useState<Review>();
  const [result, setResult] = useState<CopyResult>();
  const writingNow = useSyncExternalStore(subscribe, () => writing);
  const active = useRef<Review | null>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const restore = useRef(false);
  const expired = useDeadline(review && review.at + copyLifetime);
  const mounted = useRef(false);

  function finish(outcome?: CopyResult) {
    active.current = null;
    restore.current = true;
    setReview(undefined);
    setResult(outcome);
  }

  useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  useLayoutEffect(() => {
    if (writingNow) return;
    if (review && expired) finish("expired");
    else if (review) cancel.current?.focus();
    else if (restore.current) {
      restore.current = false;
      if (document.activeElement === document.body) trigger.current?.focus();
    }
  }, [review, expired, writingNow]);

  function open() {
    if (!mounted.current || writing || !current() || active.current) return;
    const s = fleet.getState();
    if (!s.subscriptionId) return;
    const target = copyTarget(task, s.generation, s.subscriptionId);
    if (!target) return;
    active.current = { target, at: Date.now() };
    setResult(undefined);
    setReview(active.current);
  }

  async function confirm() {
    if (!mounted.current || writing || !review || active.current !== review || !current()) return;
    active.current = null;
    markWriting(true);
    let outcome: CopyResult = "unknown";
    try {
      if (current()) outcome = await copyReviewedId(task, review.target, review.at);
    } catch {
      outcome = "unknown";
    } finally {
      markWriting(false);
      if (mounted.current && current()) finish(outcome);
    }
  }

  if (review) return <div className="basis-full space-y-2 break-words text-[var(--taomni-text)]" role="group"
    aria-describedby={description} aria-label={t("orchestration.taskCopyOpen")} data-testid="fleet-task-copy-review"
    onKeyDown={(event) => {
      if (event.key !== "Escape" || event.repeat || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229
        || event.defaultPrevented || writing) return;
      event.preventDefault();
      event.stopPropagation();
      finish();
    }}>
    <p id={description}>{t("orchestration.taskCopyWarning")}</p>
    <code className="block break-all">{task.id}</code>
    <div className="flex flex-wrap gap-2">
      <Button ref={cancel} type="button" data-testid="fleet-task-copy-cancel" disabled={writingNow}
        onClick={() => { if (!writing) finish(); }}>{t("orchestration.taskCopyCancel")}</Button>
      <Button type="button" data-testid="fleet-task-copy-confirm" busy={writingNow} disabled={writingNow || expired}
        onClick={() => void confirm()}>{t("orchestration.taskCopyConfirm")}</Button>
    </div>
  </div>;
  return <>
    <Button ref={trigger} type="button" variant="ghost" data-testid="fleet-task-copy-open"
      disabled={writingNow} onClick={open}>{t("orchestration.taskCopyOpen")}</Button>
    {result && <span role={result === "written" ? "status" : "alert"} data-testid="fleet-task-copy-result"
      className="basis-full">{t(resultLabels[result])}</span>}
  </>;
}
