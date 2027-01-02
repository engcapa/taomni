import { useId, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import { orchestrationRequest, type OrchestrationRun, type OrchestrationTask } from "../../lib/orchestration/ipc";
import { nanoUsd } from "../../lib/orchestration/nanoUsd";
import {
  raceDraft, raceListed, raceModels, raceRefusal, raceRegistration, raceSource, type RaceRegistration,
} from "../../lib/orchestration/raceStart";
import { observeOwner } from "../../stores/observedOwner";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { observeRaceList, raceActor, raceContext, sourceIdentity } from "../../stores/raceStartOwner";
import { Button } from "../ui/Button";
import { usd } from "./budgetPeriod";
import { useObservedOwner } from "./useObservedOwner";

type Props = {
  run: OrchestrationRun;
  task: OrchestrationTask;
  busy: boolean;
  pending: RefObject<boolean>;
  setBusy: (busy: boolean) => void;
  clear: () => void;
};
type Flight = { current: () => boolean; release: (unmounted?: boolean) => void };
type Outcome = { binding: string; step: string; receipt?: RaceRegistration };
type Inputs = { binding: string; text: string; limit: string };

export function FleetRaceStart({ run, task, busy, pending, setBusy, clear }: Props) {
  const t = useT();
  const heading = useId();
  const actor = useObservedOwner(task.id, raceActor);
  const owner = useObservedOwner(task.id, raceContext);
  const [inputs, edit] = useState<Inputs>();
  const [outcome, report] = useState<Outcome>();
  const [submitted, setSubmitted] = useState(false);
  const active = useRef<Flight | null>(null);
  const opener = useRef<HTMLButtonElement | null>(null);
  const result = useRef<HTMLParagraphElement | null>(null);
  const state = fleet.getState();
  const source = raceSource(run, task);
  const liveRun = state.runs.find((row) => row.id === run.id);
  const liveTask = state.tasks.find((row) => row.id === task.id);
  const matched = source && liveRun && liveTask && sourceIdentity(run, task) === sourceIdentity(liveRun, liveTask);
  const binding = matched && owner.binding;
  const entry = inputs?.binding === binding ? inputs : undefined;
  const text = entry?.text ?? "";
  const limit = entry?.limit ?? "";
  const draft = raceDraft(text, limit);
  const costs = draft && {
    count: draft.models.length, amount: usd(draft.perModelBudgetNano),
    total: usd(String(BigInt(draft.perModelBudgetNano) * BigInt(draft.models.length))),
  };
  const notice = outcome && outcome.binding === raceContext(state, task.id) ? outcome : undefined;
  const registered = notice?.step === "raceStartRegistered";
  const uncertain = notice?.step === "raceStartUnknown" || notice?.step === "raceStartUnlisted";

  useLayoutEffect(() => () => active.current?.release(true), []);
  useLayoutEffect(() => {
    if (active.current && (!matched || !active.current.current())) active.current.release();
    if (inputs && inputs.binding !== binding) edit(undefined);
  }, [actor.binding, binding, matched, inputs]);
  useLayoutEffect(() => {
    if (!outcome) return;
    function observe() {
      if (raceContext(fleet.getState(), task.id) !== outcome?.binding) report(undefined);
    }
    const stop = observeOwner(fleet.subscribe, observe);
    observe();
    return stop;
  }, [task.id, outcome]);
  useLayoutEffect(() => {
    if (busy || !opener.current) return;
    const button = opener.current;
    opener.current = null;
    const doc = button.ownerDocument;
    if (doc.activeElement !== button && doc.activeElement !== doc.body && doc.activeElement?.isConnected) return;
    (result.current ?? button).focus();
  }, [busy, outcome]);

  function update(next: { text?: string; limit?: string }) {
    if (!binding || !owner.current() || submitted) return;
    active.current?.release();
    report(undefined);
    edit({ binding, text, limit, ...next });
  }

  async function review(button: HTMLButtonElement, recheck = false) {
    if (!binding || !source || !owner.current() || busy || pending.current || active.current) return;
    if (recheck ? !uncertain : uncertain || !draft || !costs) return;
    const controller = new AbortController();
    let timer: number | undefined;
    let list: ReturnType<typeof observeRaceList> | undefined;
    const flight: Flight = {
      current: owner.current,
      release(unmounted = false) {
        if (active.current !== flight) return;
        active.current = null;
        controller.abort();
        window.clearTimeout(timer);
        list?.stop();
        pending.current = false;
        if (!unmounted) {
          setBusy(false);
          setSubmitted(false);
        }
      },
    };
    const live = () => active.current === flight && flight.current();
    function finish(step: string, receipt?: RaceRegistration) {
      if (!live()) return;
      const key = raceContext(fleet.getState(), task.id);
      if (key) report({ binding: key, step, receipt });
    }
    active.current = flight;
    pending.current = true;
    opener.current = button;
    setBusy(true);
    clear();
    let receipt = recheck ? notice?.receipt : undefined;
    try {
      if (!recheck) {
        if (!draft || !costs) return;
        const confirmed = await confirmAppDialog({
          signal: controller.signal, danger: true, title: t("orchestration.raceStartReview"),
          message: t("orchestration.raceStartPrompt", {
            runId: source.runId, taskId: source.sourceTaskId, revision: source.sourceRevision,
            models: draft.models.join("\n"), ...costs,
          }), confirmLabel: t("orchestration.raceStart"),
        });
        if (!live() || !confirmed) return;
      }
      setSubmitted(true);
      report(undefined);
      const watcher = list = observeRaceList();
      flight.current = () => actor.current() && watcher.current();
      timer = window.setTimeout(() => {
        finish(receipt ? "raceStartUnlisted" : "raceStartUnknown", receipt);
        flight.release();
      }, 60_000);
      if (!recheck && draft) {
        const request = { ...source, ...draft, generation: watcher.origin.generation, humanConfirmed: true };
        const id = "race-create-" + crypto.randomUUID();
        const response = await orchestrationRequest("race.create", request, id);
        // Even an ambiguous reply may arrive while a publication is loading.
        // Keep it on the original actor until that specific read has settled.
        await watcher.settled();
        if (!live()) return;
        const rejection = raceRefusal(response, id);
        if (rejection) return finish(rejection);
        edit(undefined);
        receipt = raceRegistration(response, id, request, watcher.origin.tasks, watcher.origin.watermarkSeq);
        if (!receipt) return finish("raceStartUnknown");
      }
      const after = await watcher.read();
      if (!live()) return;
      if (!receipt) return finish("raceStartInspect");
      const listed = after && raceListed(receipt, source.runId, after.tasks, after.watermarkSeq);
      finish(listed ? "raceStartRegistered" : "raceStartUnlisted", receipt);
    } catch {
      if (live()) finish(receipt ? "raceStartUnlisted" : "raceStartUnknown", receipt);
    } finally {
      flight.release();
    }
  }

  if (!binding) return actor.binding && submitted ? <p role="status">{t("orchestration.raceStartWorking")}</p> : null;
  return <section aria-labelledby={heading} className="min-w-0 space-y-2 rounded border border-[var(--taomni-card-border)] p-3">
    <h3 id={heading} className="font-medium">{t("orchestration.raceStartHeading")}</h3>
    <p>{t("orchestration.raceStartTerms")}</p>
    <label className="block">{t("orchestration.raceStartLimit")}
      <input className="taomni-input w-full" data-testid="fleet-race-limit" inputMode="decimal"
        aria-invalid={!!limit && !nanoUsd(limit)} value={limit} disabled={uncertain}
        onChange={(event) => update({ limit: event.currentTarget.value })} />
    </label>
    {limit && !nanoUsd(limit) && <p className="text-ui-warning">{t("orchestration.raceStartInvalidLimit")}</p>}
    <label className="block">{t("orchestration.models")}
      <textarea className="taomni-input w-full" data-testid="fleet-race-models" rows={3}
        aria-invalid={!!text && !raceModels(text)} value={text} disabled={uncertain}
        onChange={(event) => update({ text: event.currentTarget.value })} />
    </label>
    {text && !raceModels(text) && <p className="text-ui-warning">{t("orchestration.raceStartInvalidModels")}</p>}
    {costs && <p role="status" data-testid="fleet-race-total">{t("orchestration.raceStartTotal", costs)}</p>}
    <Button data-testid="fleet-race-create" disabled={!draft || busy || uncertain}
      onClick={(event) => void review(event.currentTarget)}>{t("orchestration.raceStartReview")}</Button>
    {submitted && <p role="status">{t("orchestration.raceStartWorking")}</p>}
    {notice && <p tabIndex={-1} ref={result} role={registered ? "status" : "alert"}
      className={registered ? "break-words" : "break-words text-ui-warning"}
      data-testid={registered ? "fleet-race-registered" : "fleet-race-error"}>
      {t("orchestration." + notice.step, { count: notice.receipt?.taskIds.length ?? 0, raceId: notice.receipt?.raceId ?? "" })}
    </p>}
    {uncertain && <Button data-testid="fleet-race-recheck" disabled={busy}
      onClick={(event) => void review(event.currentTarget, true)}>{t("orchestration.raceStartRecheck")}</Button>}
  </section>;
}
