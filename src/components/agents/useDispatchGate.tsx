import { useId, useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import { confirmedGate, dispatchOffer, gateApplied, type DispatchGate } from "../../lib/orchestration/dispatchGate";
import { orchestrationRequest } from "../../lib/orchestration/ipc";
import { observeOwner } from "../../stores/observedOwner";
import { useOrchestrationStore as fleet, type OrchestrationUiState as State } from "../../stores/orchestrationStore";
import { watchTaskReadback } from "../../stores/taskReadback";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { useObservedOwner } from "./useObservedOwner";

// A dispatched offer cannot become reusable by navigating away and back.
// A new subscription supplies a distinct object, including after a lost reply.
const submitted = new WeakSet<DispatchGate>();

function principal(state: State, taskId: string) {
  const vault = useVaultStore.getState();
  if (typeof document === "undefined" || document.hidden || !state.generation || !state.subscriptionId
    || !state.connected || state.error || state.page !== "feed" || state.windowLabel !== "main"
    || state.selectedTaskId !== taskId || state.settingsOpen || state.newRunOpen
    || !state.capabilities.includes("gate.create") || vault.transitionPending || vault.requiresUnlock
    || (vault.state !== "empty" && vault.state !== "unlocked")) return null;
  const matches = state.tasks.filter((row) => row.id === taskId);
  const task = matches[0];
  if (!task || matches.length !== 1) return null;
  const runs = state.runs.filter((run) => run.id === task.runId);
  const run = runs[0];
  if (runs.length !== 1 || !run?.projectId || run.state !== "active") return null;
  return JSON.stringify([
    state.generation, vault.state, vault.securityEpoch, state.compactDetail,
    run.id, run.createdAtMs, run.projectId, run.policyVersion, task.id, task.createdAtMs, task.agentId,
  ]);
}

function context(state: State, taskId: string) {
  const actor = principal(state, taskId);
  if (!actor || state.loading) return null;
  const task = state.tasks.find((row) => row.id === taskId)!;
  return JSON.stringify([
    actor, state.subscriptionId, task.revision, task.state, task.attemptCount, task.activeDispatchId,
    task.dispatchState, task.slotHeld, task.planOnly, task.operationId, dispatchOffer(task, state.generation),
  ]);
}

type Outcome = "gateUnverified" | "gatePaused" | "gateReleased";
type Flight = { taskId: string; current: () => boolean; release: (unmount?: boolean) => void };

// Live above the dispatch-keyed task detail. The first claim can replace that
// subtree as soon as the hold is released, even before the readback finishes.
export function useDispatchGate(taskId: string | undefined) {
  const t = useT();
  const title = useId();
  const actor = useObservedOwner(taskId, principal);
  const owner = useObservedOwner(taskId, context);
  const [receipt, setReceipt] = useState<{ binding: string; outcome: Outcome }>();
  const [working, setWorking] = useState(false);
  const active = useRef<Flight | null>(null);
  const opener = useRef<HTMLButtonElement | null>(null);
  const result = useRef<HTMLParagraphElement | null>(null);

  useLayoutEffect(() => () => active.current?.release(true), []);
  useLayoutEffect(() => {
    const flight = active.current;
    if (flight && (flight.taskId !== taskId || !flight.current())) {
      opener.current = null;
      flight.release();
    }
  }, [actor.binding, owner.binding, taskId]);
  useLayoutEffect(() => {
    if (!receipt) return;
    const check = () => {
      if (!taskId || context(fleet.getState(), taskId) !== receipt.binding) setReceipt(undefined);
    };
    const stop = observeOwner(fleet.subscribe, check);
    check();
    return stop;
  }, [receipt, taskId]);
  useLayoutEffect(() => {
    if (working || !opener.current) return;
    const button = opener.current;
    opener.current = null;
    const doc = button.ownerDocument;
    if (doc.activeElement !== button && doc.activeElement !== doc.body && doc.activeElement?.isConnected) return;
    (result.current ?? button).focus();
  }, [working, receipt]);

  async function change(id: string, expected: DispatchGate, button: HTMLButtonElement) {
    if (active.current || !owner.current()) return;
    const source = fleet.getState().tasks.find((row) => row.id === id)?.dispatchGate;
    if (!source || submitted.has(source)) return;
    const controller = new AbortController();
    let timer: number | undefined;
    let readback: ReturnType<typeof watchTaskReadback> | undefined;
    const flight: Flight = {
      taskId: id, current: owner.current,
      release(unmount = false) {
        if (active.current !== flight) return;
        active.current = null;
        controller.abort();
        window.clearTimeout(timer);
        readback?.stop();
        if (!unmount) setWorking(false);
      },
    };
    const live = () => active.current === flight && flight.current();
    function report(outcome: Outcome) {
      if (!live()) return;
      const state = fleet.getState();
      const binding = context(state, id);
      if (!binding) return;
      const latest = state.tasks.find((row) => row.id === id)?.dispatchGate;
      if (outcome === "gateUnverified" && latest && typeof latest === "object") submitted.add(latest);
      setReceipt({ binding, outcome });
    }

    active.current = flight;
    opener.current = button;
    setWorking(true);
    setReceipt(undefined);
    const { gateId, revision, runId, taskRevision } = expected;
    try {
      const approved = await confirmAppDialog({
        signal: controller.signal, danger: true, title: t("orchestration.gateTitle"),
        confirmLabel: t(gateId ? "orchestration.gateAllow" : "orchestration.gatePause"),
        message: t(gateId ? "orchestration.gateRelease" : "orchestration.gateReview",
          { runId, taskId: id, taskRevision, gateId: gateId ?? "" }),
      });
      if (!live() || !approved || submitted.has(source)
        || fleet.getState().tasks.find((row) => row.id === id)?.dispatchGate !== source) return;
      const request = "dispatch-gate-" + crypto.randomUUID();
      submitted.add(source);
      timer = window.setTimeout(() => { report("gateUnverified"); flight.release(); }, 60_000);
      const reply = gateId
        ? await orchestrationRequest("gate.resolve", { expected, gateId, revision, decision: "allow" }, request)
        : await orchestrationRequest("gate.create", { expected }, request);
      if (!live()) return;
      const confirmed = confirmedGate(reply, request, expected);
      if (!confirmed) return report("gateUnverified");

      const snapshot = watchTaskReadback();
      readback = snapshot;
      flight.current = () => actor.current() && snapshot.current();
      await fleet.getState().refresh();
      if (!live()) return;
      const task = fleet.getState().tasks.find((row) => row.id === id);
      if (!snapshot.renewed() || !task || !gateApplied(task, expected, confirmed)) return report("gateUnverified");
      report(gateId ? "gateReleased" : "gatePaused");
    } catch {
      if (submitted.has(source)) report("gateUnverified");
    } finally {
      flight.release();
    }
  }

  if (!taskId || !actor.binding) return null;
  const state = fleet.getState();
  const task = state.tasks.find((row) => row.id === taskId);
  const offer = owner.binding && task ? dispatchOffer(task, state.generation) : undefined;
  const blocked = task?.dispatchGate && submitted.has(task.dispatchGate);
  const notice = receipt && receipt.binding === context(state, taskId) ? receipt.outcome : undefined;
  if (!offer && !notice && !working) return null;
  return <section data-testid="fleet-dispatch-gate" aria-labelledby={title}
    className="space-y-2 rounded border border-[var(--taomni-card-border)] p-3 text-xs">
    <h3 id={title} className="font-medium">{t("orchestration.gateTitle")}</h3>
    {offer && <>
      <p>{t(offer.gateId ? "orchestration.gateHeld" : "orchestration.gateReady", { taskId })}</p>
      <Button data-testid={offer.gateId ? "fleet-dispatch-gate-allow" : "fleet-dispatch-gate-pause"}
        busy={working} disabled={!!blocked || notice === "gateUnverified"}
        onClick={(event) => void change(taskId, offer, event.currentTarget)}>
        {t(offer.gateId ? "orchestration.gateAllow" : "orchestration.gatePause")}
      </Button>
    </>}
    {working && <p role="status">{t("orchestration.gateWorking")}</p>}
    {!working && blocked && !notice && <p role="status">{t("orchestration.gateRefresh")}</p>}
    {notice && <p data-testid="fleet-dispatch-gate-result" tabIndex={-1} ref={result}
      role={notice === "gateUnverified" ? "alert" : "status"}>
      {t("orchestration." + notice, { taskId })}
    </p>}
  </section>;
}
