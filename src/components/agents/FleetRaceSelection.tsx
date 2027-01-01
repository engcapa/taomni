import { useId, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import { orchestrationRequest } from "../../lib/orchestration/ipc";
import { preservedCount, raceClosed, raceGroups, type Contest, type RaceChoice } from "../../lib/orchestration/raceSelection";
import { observeOwner } from "../../stores/observedOwner";
import { useOrchestrationStore as fleet, type OrchestrationUiState as State } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { useObservedOwner } from "./useObservedOwner";

function principal(state: State, taskId: string) {
  const vault = useVaultStore.getState();
  if (typeof document === "undefined" || document.hidden || !state.generation || !state.subscriptionId || state.windowLabel !== "main"
    || !state.connected || state.error || state.page !== "feed" || state.selectedTaskId !== taskId
    || state.settingsOpen || state.newRunOpen || !state.capabilities.includes("run.tools")
    || !state.capabilities.includes("race.select") || vault.requiresUnlock || vault.transitionPending
    || (vault.state !== "empty" && vault.state !== "unlocked")) return null;
  const tasks = state.tasks.filter((row) => row.id === taskId);
  const task = tasks[0];
  if (tasks.length !== 1 || !task) return null;
  const runs = state.runs.filter((row) => row.id === task.runId);
  const run = runs[0];
  if (runs.length !== 1 || !run?.projectId || (run.state !== "active" && run.state !== "settled")) return null;
  return JSON.stringify([
    state.generation, vault.state, vault.securityEpoch, run.id, run.projectId, run.createdAtMs, run.state, run.policyVersion,
    task.id, task.createdAtMs, task.revision, task.state, task.activeDispatchId, task.dispatchState,
  ]);
}

function context(state: State, taskId: string) {
  const actor = principal(state, taskId);
  if (!actor || state.loading) return null;
  const task = state.tasks.find((row) => row.id === taskId)!;
  return JSON.stringify([actor, state.subscriptionId, raceGroups(state.tasks, task.runId)]);
}

// A command may refresh once. Do not follow an unrelated subscription or
// replace the contestant list while that refresh is still in flight.
function watchReadback() {
  const start = fleet.getState();
  let invalid = false;
  let started = false;
  let renewed: State | undefined;
  const stop = fleet.subscribe((state) => {
    // Other listeners clear their own state inside the publication. A nested
    // notification can arrive first, with both loading flags already false.
    if (state.loading) started = true;
    else if (started && !renewed) renewed = state;
    const snapshot = renewed ?? start;
    if ((renewed && state.loading) || state.subscriptionId !== snapshot.subscriptionId || state.tasks !== snapshot.tasks) {
      invalid = true;
    }
  });
  return {
    stop,
    current: () => !invalid,
    renewed: () => !!renewed && renewed.subscriptionId !== start.subscriptionId,
  };
}

type Props = {
  taskId: string;
  runId: string;
  busy: boolean;
  pending: RefObject<boolean>;
  setBusy: (value: boolean) => void;
  clear: () => void;
};
type Flight = { current: () => boolean; release: (unmount?: boolean) => void };
type Receipt = { binding: string; choice: RaceChoice; count?: number };

export function FleetRaceSelection({ taskId, runId, pending, busy, setBusy, clear }: Props) {
  const t = useT();
  const heading = useId();
  const actor = useObservedOwner(taskId, principal);
  const owner = useObservedOwner(taskId, context);
  const tasks = fleet((state) => state.tasks);
  const [selection, setSelection] = useState<{ binding: string; raceId: string; task: string }>();
  const [receipt, setReceipt] = useState<Receipt>();
  const [working, setWorking] = useState<string>();
  const active = useRef<Flight | null>(null);
  const opener = useRef<HTMLButtonElement | null>(null);
  const result = useRef<HTMLParagraphElement | null>(null);

  useLayoutEffect(() => () => active.current?.release(true), []);
  useLayoutEffect(() => {
    if (active.current && !active.current.current()) active.current.release();
    if (selection && selection.binding !== owner.binding) setSelection(undefined);
  }, [owner.binding, actor.binding, selection]);
  useLayoutEffect(() => {
    if (!receipt) return;
    function changed() {
      if (context(fleet.getState(), taskId) !== receipt?.binding) setReceipt(undefined);
    }
    const stop = observeOwner(fleet.subscribe, changed);
    changed();
    return stop;
  }, [receipt, taskId]);
  useLayoutEffect(() => {
    if (busy || !opener.current) return;
    const button = opener.current;
    opener.current = null;
    const doc = button.ownerDocument;
    if (doc.activeElement !== button && doc.activeElement !== doc.body && doc.activeElement?.isConnected) return;
    (result.current ?? button).focus();
  }, [busy, receipt]);

  async function choose(group: Contest, button: HTMLButtonElement) {
    if (pending.current || busy || active.current || (receipt && receipt.count === undefined)
      || !selection || selection.binding !== owner.binding || selection.raceId !== group.id || !owner.current()) return;
    const member = group.members.find((row) => row.id === selection.task);
    if (!member?.dispatch) return;
    const choice = { raceId: group.id, winnerTaskId: member.id, expectedDispatchId: member.dispatch };
    const params = { ...choice, generation: fleet.getState().generation, runId };
    const controller = new AbortController();
    let timer: number | undefined;
    let readback: ReturnType<typeof watchReadback> | undefined;
    const flight: Flight = {
      current: owner.current,
      release(unmount = false) {
        if (active.current !== flight) return;
        active.current = null;
        controller.abort();
        window.clearTimeout(timer);
        readback?.stop();
        pending.current = false;
        if (!unmount) {
          setWorking(undefined);
          setBusy(false);
        }
      },
    };
    const live = () => active.current === flight && flight.current();
    function report(count?: number) {
      if (!live()) return;
      const binding = context(fleet.getState(), taskId);
      if (binding) setReceipt({ binding, choice, count });
      setSelection(undefined);
    }
    active.current = flight;
    pending.current = true;
    opener.current = button;
    setBusy(true);
    setReceipt(undefined);
    clear();
    try {
      const confirmed = await confirmAppDialog({
        signal: controller.signal, danger: true, title: t("orchestration.raceSelection"),
        message: t("orchestration.raceReview", params), confirmLabel: t("orchestration.raceConfirm"),
      });
      if (!live() || !confirmed) return;
      setWorking(group.id);
      const id = "race-select-" + crypto.randomUUID();
      timer = window.setTimeout(() => { report(); flight.release(); }, 60_000);
      const reply = await orchestrationRequest("race.select", params, id);
      if (!live()) return;
      const count = preservedCount(reply, id, choice, group.members.length);
      if (count === undefined) return report();
      // Only this confirmed command may renew the subscription to read the closed group.
      // Keep watching the original actor, task, run and generation during renewal.
      const snapshot = watchReadback();
      readback = snapshot;
      flight.current = () => actor.current() && snapshot.current();
      await fleet.getState().refresh();
      if (!live()) return;
      report(snapshot.renewed() && raceClosed(fleet.getState().tasks, runId, group, member.id) ? count : undefined);
    } catch {
      report();
    } finally {
      flight.release();
    }
  }

  const waiting = working && actor.binding && <p role="status">{t("orchestration.raceWorking")}</p>;
  if (!owner.binding) return waiting || null;
  if (!tasks.some((row) => row.id === taskId && row.runId === runId)) return null;
  const groups = raceGroups(tasks, runId);
  const notice = receipt && receipt.binding === context(fleet.getState(), taskId) ? receipt : undefined;
  if (!groups.length && !notice) return waiting || null;
  const uncertain = notice && notice.count === undefined;
  return <section data-testid="fleet-race-selection" aria-labelledby={heading}
    className="min-w-0 space-y-2 rounded border border-[var(--taomni-card-border)] p-3">
    <h3 className="font-medium" id={heading}>{t("orchestration.raceSelection")}</h3>
    {groups.map((group) => {
      const value = selection?.binding === owner.binding && selection.raceId === group.id ? selection.task : "";
      const available = group.members.some((row) => row.dispatch);
      return <fieldset key={group.id} className="min-w-0 space-y-2" data-testid="fleet-race-contest">
        <legend className="break-all">{t("orchestration.raceContest", { raceId: group.id })}</legend>
        <label className="block">{t("orchestration.raceCandidate")}
          <select className="taomni-input w-full" data-testid="fleet-race-candidate" value={value}
            disabled={busy || !available || uncertain} onChange={(event) => {
              if (!pending.current && owner.binding && owner.current() && !uncertain) {
                setSelection({ binding: owner.binding, raceId: group.id, task: event.currentTarget.value });
              }
            }}>
            <option value="">{t("orchestration.raceNoChoice")}</option>
            {group.members.map((row) => <option key={row.id} disabled={!row.dispatch} value={row.id}>
              {[row.model, row.id, !row.dispatch && t("orchestration.raceUnavailable")].filter(Boolean).join(" · ")}
            </option>)}
          </select>
        </label>
        {!available && <p data-testid="fleet-race-blocked">{t("orchestration.raceBlocked")}</p>}
        <Button data-testid="fleet-race-choose" busy={working === group.id}
          disabled={busy || uncertain || !group.members.some((row) => row.id === value && row.dispatch)}
          onClick={(event) => void choose(group, event.currentTarget)}>{t("orchestration.selectWinner")}</Button>
      </fieldset>;
    })}
    {waiting}
    {notice && <p data-testid="fleet-race-receipt" ref={result} tabIndex={-1}
      className="whitespace-pre-line break-all" role={uncertain ? "alert" : "status"}>
      {notice.count === undefined ? t("orchestration.raceUnverified")
        : t("orchestration.raceVerified", { ...notice.choice, count: notice.count })}
    </p>}
  </section>;
}
