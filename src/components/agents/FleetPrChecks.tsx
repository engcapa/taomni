import { type KeyboardEvent, type RefObject, useId, useLayoutEffect, useRef, useState } from "react";
import { getLocale, useT } from "../../lib/i18n";
import { readPrChecks, validPr, type CheckState, type PrPage, type PrTarget } from "../../lib/orchestration/prChecks";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

const stateLabels: Record<CheckState, string> = {
  success: "checksSuccess", failure: "checksFailure", waiting: "checksQueued", running: "checksRunning",
  actionRequired: "checksActionRequired", cancelled: "checksCancelled", startupFailure: "checksStartupFailure",
  timedOut: "checksTimedOut", stale: "checksStale", neutral: "checksNeutral", skipped: "checksSkipped", unknown: "checksUnknown",
};
const statusLabels = {
  waiting: "checksWaiting", paused: "checksPaused", terminated: "checksTerminated",
  failed: "checksFailed", observed: "checksObserved",
};
type Reader = RefObject<HTMLButtonElement | null>;
type Props = Omit<PrTarget, "prNumber"> & { number: string; epoch: number; revision: string; readButton: Reader };
type Result = { failure: "expired" | "unavailable" } | { page: PrPage };

export function usePrInputs(repoId: string, number: string) {
  const t = useT();
  const uid = useId();
  const readButton = useRef<HTMLButtonElement>(null);
  const invalidRepo = !!repoId && !validPr(repoId, "1");
  const invalidNumber = !!number && !validPr("a/b", number);
  function read(event: KeyboardEvent<HTMLInputElement>) {
    if (event.key !== "Enter" || event.nativeEvent.isComposing || event.keyCode === 229 || event.repeat
      || event.ctrlKey || event.metaKey || event.altKey || event.shiftKey || !readButton.current
      || readButton.current.disabled) return;
    event.preventDefault();
    event.stopPropagation();
    readButton.current.click();
  }
  const shared = { className: "taomni-input w-full", spellCheck: false, autoComplete: "off", onKeyDown: read };
  return {
    readButton,
    repository: { ...shared, "aria-invalid": invalidRepo, "aria-describedby": invalidRepo ? uid + "-repo" : undefined },
    number: { ...shared, "aria-invalid": invalidNumber, "aria-describedby": invalidNumber ? uid + "-pr" : undefined },
    repoHint: invalidRepo && <p id={uid + "-repo"} className="text-[var(--taomni-danger-text)]" role="alert" data-testid="fleet-pr-repository-error">
      {t("orchestration.checksRepoError")}
    </p>,
    numberHint: invalidNumber && <p id={uid + "-pr"} className="text-[var(--taomni-danger-text)]" role="alert" data-testid="fleet-pr-number-error">
      {t("orchestration.checksNumberError")}
    </p>,
  };
}

function current(target: PrTarget, epoch: number, revision: string) {
  const vault = useVaultStore.getState();
  const state = useOrchestrationStore.getState();
  return !vault.requiresUnlock && !vault.transitionPending && vault.state !== "locked" && vault.securityEpoch === epoch
    && state.connected && state.windowLabel === "main" && state.generation === target.generation
    && state.capabilities.includes("pr.checks")
    && state.runs.some((run) => run.id === target.runId && (run.state === "active" || run.state === "settled"))
    && state.tasks.some((task) => task.id === target.taskId && task.runId === target.runId && !task.parentTaskId
      && task.revision === revision);
}

// The owner keys this view by the complete selection, including the
// raw number. Editing a field unmounts the previous request immediately.
export function FleetPrChecks({ epoch, revision, number, readButton, ...scope }: Props) {
  const t = useT();
  const locale = getLocale();
  const target: PrTarget = { ...scope, prNumber: Number(number) };
  const [value, setValue] = useState<Result>();
  const [busy, setBusy] = useState(false);
  const serial = useRef(0);
  const pending = useRef(false);
  const nextButton = useRef<HTMLButtonElement>(null);
  const focus = useRef<"read" | "next" | null>(null);
  const page = value && "page" in value ? value.page : undefined;
  const report = page?.report;
  const allowed = validPr(scope.repoId, number);
  const date = (ms: number) => new Date(ms).toLocaleString(locale);

  useLayoutEffect(() => () => { ++serial.current; }, []);
  useLayoutEffect(() => {
    if (busy || !focus.current) return;
    const button = focus.current === "next" && nextButton.current ? nextButton.current : readButton.current;
    focus.current = null;
    if (document.activeElement === document.body || !document.activeElement) button?.focus();
  }, [busy, value]);

  function withdraw(expired = false) {
    ++serial.current;
    pending.current = false;
    setBusy(false);
    focus.current = "read";
    setValue(expired ? { failure: "expired" } : undefined);
    if (!expired) readButton.current?.focus();
  }

  useLayoutEffect(() => {
    if (!report) return;
    const remaining = report.expiresAtMs - Date.now();
    if (remaining <= 0) { withdraw(true); return; }
    const timer = window.setTimeout(() => withdraw(true), remaining);
    return () => window.clearTimeout(timer);
  }, [report]);

  async function read(previous?: PrPage) {
    if (!allowed || pending.current || !current(target, epoch, revision)) return;
    const request = ++serial.current;
    pending.current = true;
    setBusy(true);
    setValue(undefined);
    try {
      const result = await readPrChecks(target, previous);
      if (serial.current === request && current(target, epoch, revision)) {
        focus.current = previous ? "next" : "read";
        setValue({ page: result });
      }
    } catch {
      if (serial.current === request && current(target, epoch, revision)) {
        focus.current = "read";
        setValue({ failure: "unavailable" });
      }
    } finally {
      if (serial.current === request) {
        pending.current = false;
        setBusy(false);
      }
    }
  }

  return <section className="space-y-2" aria-label={t("orchestration.checksRead")} data-testid="fleet-pr-checks">
    <p>{t("orchestration.checksHelp")}</p>
    <div className="flex flex-wrap gap-2">
      <Button ref={readButton} busy={busy} disabled={!allowed} data-testid="fleet-pr-read"
        onClick={() => void read()}>{t("orchestration.checksRead")}</Button>
      {(value || busy) && <Button data-testid="fleet-pr-clear" onClick={() => withdraw()}>
        {t(busy ? "orchestration.checksStop" : "orchestration.checksClear")}
      </Button>}
    </div>
    {value && "failure" in value && <p role="alert" data-testid="fleet-pr-error">
      {t(value.failure === "expired" ? "orchestration.checksExpired" : "orchestration.checksUnavailable")}
    </p>}
    {page && <div className="space-y-2">
      <p role="status" data-testid="fleet-pr-status">
        {t("orchestration." + statusLabels[page.status], { count: page.failures })}
      </p>
      <p className="break-all" data-testid="fleet-pr-head">
        {t("orchestration.checksHead", { head: page.head })}
      </p>
      {page.nextPollAtMs && page.status !== "paused" && page.status !== "terminated" && <p>
        {t("orchestration.checksDue", { time: date(page.nextPollAtMs) })}
      </p>}
      {report && <div data-testid="fleet-pr-report" className="space-y-2">
        <p>{t("orchestration.checksTime", { time: date(report.observedAtMs), expires: date(report.expiresAtMs) })}</p>
        <p data-testid="fleet-pr-totals">{t("orchestration.checksTotals", report.totals)}</p>
        <p>{t("orchestration.checksExcluded", { count: report.excluded })}</p>
        <p data-testid="fleet-pr-reviews">{t("orchestration.checksReviews", report.reviews)}</p>
        <p>{t("orchestration.checksComments", { issue: report.issueComments, inline: report.inlineComments })}</p>
        {report.total === 0 ? <p>{t("orchestration.checksEmpty")}</p> : <>
          <p role="status" data-testid="fleet-pr-range">
            {t("orchestration.checksRange", { start: report.offset + 1, end: report.checks.length, total: report.total })}
          </p>
          <ul data-testid="fleet-pr-list" className="space-y-1">
            {report.checks.slice(report.offset).map((row) => <li key={row.id} className="break-words">
              <strong>{t("orchestration." + stateLabels[row.state])}</strong>
              {" · "}{row.name ?? t("orchestration.checksUnnamed")} · #{row.id}
            </li>)}
          </ul>
          {report.next !== null && <Button ref={nextButton} data-testid="fleet-pr-next"
            onClick={() => void read(page)}>{t("orchestration.checksNext")}</Button>}
        </>}
      </div>}
    </div>}
  </section>;
}
