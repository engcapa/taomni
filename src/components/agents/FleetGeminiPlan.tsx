import { invoke } from "@tauri-apps/api/core";
import { useCallback, useId, useLayoutEffect, useRef, useState, useSyncExternalStore, type Dispatch, type SetStateAction } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import { geminiAgent } from "../../lib/orchestration/geminiReview";
import {
  questionDecision, questionReview, replacementTarget, sameQuestion, separateReceipt,
  type QuestionReview, type QuestionTarget,
} from "../../lib/orchestration/geminiQuestion";
import type { OrchestrationRun, OrchestrationTask } from "../../lib/orchestration/ipc";
import { canReviewModel } from "../../lib/orchestration/modelReview";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { usd } from "./budgetPeriod";
import { useDeadline } from "./FleetApproval";
import { useObservedOwner } from "./useObservedOwner";

const command = "orchestration_model_review";

interface Props {
  run: OrchestrationRun;
  task: OrchestrationTask;
  generation: string;
  active: string | null;
  setActive: Dispatch<SetStateAction<string | null>>;
  clearApproval: () => void;
}

function pending(task: OrchestrationTask, run: OrchestrationRun) {
  return task.planOnly === true && task.state === "ready" && task.activeDispatchId == null && task.dispatchState == null
    && task.failureReason == null && task.attemptCount === 0 && task.parentTaskId == null && !task.slotHeld
    && task.operationId == null && (task.dependsOn === undefined || (Array.isArray(task.dependsOn) && !task.dependsOn.length))
    && task.agentId === geminiAgent && task.runId === run.id && run.leadAgent === geminiAgent
    && run.state === "active" && Array.isArray(task.requestedScope) && task.requestedScope.length === 2
    && task.requestedScope.includes("model.request") && task.requestedScope.includes("worktree:read");
}

type State = ReturnType<typeof useOrchestrationStore.getState>;
function current(state: State, task: OrchestrationTask, run: OrchestrationRun, generation: string) {
  const vault = useVaultStore.getState();
  if (document.hidden || vault.state !== "unlocked" || vault.requiresUnlock || vault.transitionPending
    || !state.connected || !state.subscriptionId || !generation || state.loading || state.settingsOpen || state.newRunOpen
    || state.windowLabel !== "main" || state.generation !== generation
    || state.page !== "feed" || state.selectedTaskId !== task.id
    || !canReviewModel(task.agentId, state.capabilities)
    || !["run.plan", "model.geminiDialog", "model.geminiQuestionOnly"].every((label) => state.capabilities.includes(label))) return null;
  // The replacement cancels exactly one unapproved task. A different run
  // is independent unless its task references this question.
  const tasks = state.tasks.filter((item) => item.id === task.id);
  const runs = state.runs.filter((item) => item.id === run.id);
  const live = tasks[0];
  const origin = runs[0];
  if (tasks.length !== 1 || runs.length !== 1 || !live || !origin || !pending(task, run) || !pending(live, origin)
    || origin.projectId !== run.projectId || origin.baseRef !== run.baseRef || origin.objective !== run.objective
    || origin.createdAtMs !== run.createdAtMs || live.createdAtMs !== task.createdAtMs || live.revision !== task.revision
    || live.baseCommit !== task.baseCommit || state.approvals.some((row) => row.runId === run.id)
    || state.tasks.some((row) => row.id !== task.id && (row.runId === run.id || row.parentTaskId === task.id
      || row.dependsOn?.includes(task.id)))) return null;
  return JSON.stringify([generation, state.subscriptionId, vault.securityEpoch, run.id, task.id, task.revision]);
}

export function FleetGeminiPlan(props: Props) {
  const { run, task, generation } = props;
  const resolve = useCallback((state: State) => current(state, task, run, generation), [task, run, generation]);
  const owner = useObservedOwner(task.id, resolve);
  const subscriptionId = useOrchestrationStore((state) => state.subscriptionId);
  if (!subscriptionId || !owner.binding) return null;
  const target = { generation, subscriptionId, taskId: task.id, runId: run.id, revision: task.revision };
  return <Review key={owner.binding} {...props} currentOwner={owner.current} target={target} />;
}

function read(target: QuestionTarget) {
  return invoke<unknown>(command, { request: { ...target, followup: { action: "review" } } });
}

const messages = {
  stale: "orchestration.geminiPlanStale",
  lost: "orchestration.geminiPlanUnknown",
  expired: "orchestration.geminiPlanExpired",
  saved: "orchestration.geminiPlanReplaced",
} as const;

// A replacement already submitted to Core cannot be withdrawn by closing
// its task card. Keep only the plan identity until this operation returns.
const replacements = new Set<string>();
const listeners = new Set<() => void>();

function observeReplacements(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

function notifyReplacements() {
  for (const listener of listeners) listener();
}

function Review({ task, run, target, currentOwner, active, setActive, clearApproval }:
  Props & { target: QuestionTarget; currentOwner: () => boolean }) {
  const t = useT();
  const [view, setView] = useState<QuestionReview>();
  const [notice, setNotice] = useState<keyof typeof messages>();
  const [action, setAction] = useState<"review" | "replace">();
  const plan = JSON.stringify([target.generation, target.runId, target.taskId, target.revision]);
  const inFlight = useSyncExternalStore(observeReplacements, () => replacements.has(plan));
  const waiting = inFlight && action !== "replace";
  const busy = action !== undefined || waiting;
  const [cancel, setCancel] = useState(false);
  const [create, setCreate] = useState(false);
  const [fund, setFund] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const change = useRef<HTMLButtonElement>(null);
  const remove = useRef<HTMLInputElement>(null);
  const draft = useRef<HTMLInputElement>(null);
  const amount = useRef<HTMLInputElement>(null);
  const attempt = useRef<AbortController | null>(null);
  const focus = useRef<"read" | "replace" | null>(null);
  const lock = useId();
  const elsewhere = active !== null && active !== lock;
  const expires = view && view.status !== "ordinary" ? view.expiresAtMs : undefined;
  const expired = useDeadline(expires);

  function reset() {
    setView(undefined);
    setNotice(undefined);
    setCancel(false);
    setCreate(false);
    setFund(false);
  }

  function release() {
    setActive((prior) => prior === lock ? null : prior);
  }

  function clear(status?: keyof typeof messages) {
    attempt.current?.abort();
    attempt.current = null;
    reset();
    release();
    setNotice(status);
    setAction(undefined);
    focus.current = status && status !== "saved" ? "read" : null;
  }

  useLayoutEffect(() => {
    if (!busy && focus.current && !document.hidden) {
      const ref = focus.current === "replace" ? change : button;
      focus.current = null;
      ref.current?.focus({ preventScroll: true });
    }
  });

  useLayoutEffect(() => () => {
    attempt.current?.abort();
    attempt.current = null;
    release();
  }, [lock, setActive]);

  useLayoutEffect(() => {
    if (!waiting || elsewhere) return;
    setActive(lock);
    clearApproval();
    reset();
    setNotice("lost");
    return release;
  }, [waiting, elsewhere, lock, setActive]);

  useLayoutEffect(() => {
    if (expired || elsewhere) clear(expired ? "expired" : undefined);
  }, [expired, elsewhere]);

  function live(controller: AbortController) {
    return !controller.signal.aborted && controller === attempt.current && currentOwner();
  }

  function begin(kind: "review" | "replace") {
    const controller = new AbortController();
    attempt.current = controller;
    setActive(lock);
    clearApproval();
    setAction(kind);
    return controller;
  }

  async function inspect() {
    if (busy || elsewhere || attempt.current || replacements.has(plan) || !currentOwner()) return;
    const controller = begin("review");
    reset();
    try {
      if (!live(controller)) return;
      const result = await read(target);
      if (!live(controller)) return;
      if (!questionReview(result, target, run.objective)) throw new Error();
      focus.current = "read";
      setView({ ...result });
      if (result.status !== "paired") release();
    } catch {
      if (live(controller)) clear("stale");
    } finally {
      if (attempt.current === controller) {
        attempt.current = null;
        setAction(undefined);
      }
    }
  }

  async function replace() {
    if (view?.status !== "paired" || busy || elsewhere || attempt.current || expired
      || !cancel || !create || !fund || replacements.has(plan) || !currentOwner()) return;
    const approved = () => remove.current?.checked && draft.current?.checked && amount.current?.checked;
    if (!approved() || Date.now() >= view.expiresAtMs) return;
    const controller = begin("replace");
    const stillCurrent = () => live(controller) && approved() && Date.now() < view.expiresAtMs;
    const label = t("orchestration.geminiPlanReplace");
    let submitted = false;
    try {
      const confirmed = await confirmAppDialog({
        title: label, confirmLabel: label, danger: true, signal: controller.signal,
        message: t("orchestration.geminiPlanConfirm", {
          task: task.id, model: view.model, account: view.accountAlias, amount: usd(view.limitNano),
        }),
      });
      if (!confirmed || !stillCurrent()) return;
      const fresh = await read(target);
      if (!stillCurrent() || !sameQuestion(fresh, view, target) || replacements.has(plan)) throw new Error();
      const request = questionDecision(target, view);
      submitted = true;
      replacements.add(plan);
      notifyReplacements();
      const reply = await invoke<unknown>(command, { request });
      if (!live(controller)) return;
      const next = replacementTarget(reply, target, view);
      if (!next) throw new Error();
      const check = await read(next);
      if (!live(controller)) return;
      if (!separateReceipt(check, next, view)) throw new Error();
      clear("saved");
      // A refresh replaces the subscription. Do not carry any display,
      // approval, or private ticket over to its successor.
      void useOrchestrationStore.getState().refresh();
    } catch {
      if (live(controller)) clear(submitted ? "lost" : "stale");
    } finally {
      if (submitted) {
        replacements.delete(plan);
        notifyReplacements();
      }
      if (attempt.current === controller) {
        attempt.current = null;
        focus.current = "replace";
        setAction(undefined);
      }
    }
  }

  return <section className="min-w-0 space-y-2 break-words text-xs text-[var(--taomni-text)]"
    data-testid="fleet-gemini-pending" aria-label={t("orchestration.geminiPlanPrivacy")}>
    <p>{t("orchestration.geminiPlanHint")}</p>
    <div className="flex flex-wrap gap-2">
      <Button ref={button} data-testid="fleet-gemini-pending-read" busy={action === "review"}
        disabled={busy || elsewhere || notice === "saved"}
        onClick={() => void inspect()}>{t("orchestration.geminiPlanPrivacy")}</Button>
      {view && <Button variant="ghost" data-testid="fleet-gemini-pending-close" disabled={busy || elsewhere}
        onClick={() => { clear(); button.current?.focus({ preventScroll: true }); }}>
        {t("orchestration.geminiPlanKeep")}
      </Button>}
    </div>
    {busy && <p role="status">{t(inFlight ? "orchestration.geminiPlanPending" : "orchestration.geminiPlanChecking")}</p>}
    {!busy && notice && <p data-testid="fleet-gemini-pending-notice" role={notice === "saved" ? "status" : "alert"}>
      {t(messages[notice])}
    </p>}
    {view?.status === "ordinary" && <p data-testid="fleet-gemini-pending-ordinary" role="status">
      {t("orchestration.geminiPlanOrdinary")}
    </p>}
    {view && view.status !== "ordinary" && !expired && <div data-testid="fleet-gemini-pending-details" className="space-y-2">
      <p>{t("orchestration.geminiPlanDetails", {
        account: view.accountAlias, model: view.model, amount: usd(view.limitNano),
        time: new Date(view.expiresAtMs).toLocaleTimeString(),
      })}</p>
      <pre data-testid="fleet-gemini-pending-question" aria-label={t("orchestration.geminiQuestion")} tabIndex={0}
        className="max-h-40 overflow-auto whitespace-pre-wrap break-all rounded bg-[var(--taomni-bg)] p-2" dir="auto">
        {view.question}
      </pre>
      {view.status === "questionOnly" ? <p data-testid="fleet-gemini-pending-alone" role="status">
        {t("orchestration.geminiPlanOnly", { task: view.previousTaskId })}
      </p> : <fieldset className="min-w-0 space-y-2" disabled={busy || elsewhere}>
        <legend className="font-medium" data-testid="fleet-gemini-pending-pair">
          {t("orchestration.geminiPlanPair", { question: view.previousQuestionBytes, answer: view.previousAnswerBytes })}
        </legend>
        <label className="flex min-h-6 items-center gap-2">
          <input ref={remove} type="checkbox" className="taomni-checkbox" data-testid="fleet-gemini-pending-discard"
            checked={cancel} onChange={(event) => setCancel(event.currentTarget.checked)} />
          {t("orchestration.geminiPlanDiscard")}
        </label>
        <label className="flex min-h-6 items-center gap-2">
          <input ref={draft} type="checkbox" className="taomni-checkbox" data-testid="fleet-gemini-pending-create"
            checked={create} onChange={(event) => setCreate(event.currentTarget.checked)} />
          {t("orchestration.geminiPlanCreate")}
        </label>
        <label className="flex min-h-6 items-center gap-2">
          <input ref={amount} type="checkbox" className="taomni-checkbox" data-testid="fleet-gemini-pending-fund"
            checked={fund} onChange={(event) => setFund(event.currentTarget.checked)} />
          {t("orchestration.geminiPlanFund", { amount: usd(view.limitNano) })}
        </label>
        <Button ref={change} data-testid="fleet-gemini-pending-replace" busy={action === "replace"}
          disabled={!cancel || !create || !fund || busy || elsewhere}
          onClick={() => void replace()}>{t("orchestration.geminiPlanReplace")}</Button>
      </fieldset>}
    </div>}
  </section>;
}
