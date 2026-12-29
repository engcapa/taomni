import type { RefObject } from "react";
import { getLocale, useT } from "../../lib/i18n";
import type { CheckState, PrPage } from "../../lib/orchestration/prChecks";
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

interface Props {
  page: PrPage;
  manual?: boolean;
  locked?: boolean;
  nextButton: RefObject<HTMLButtonElement | null>;
  onNext: () => void;
}
export function FleetPrPage({ page, nextButton, manual, locked, onNext }: Props) {
  const t = useT();
  const locale = getLocale();
  const date = (ms: number) => new Date(ms).toLocaleString(locale);
  const report = page.report;
  return <div className="space-y-2">
      <p role="status" data-testid="fleet-pr-status">
        {t(manual ? "orchestration.checksRemoteObserved" : "orchestration." + statusLabels[page.status], { count: page.failures })}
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
          {report.next !== null && <Button ref={nextButton} disabled={locked} data-testid="fleet-pr-next"
            onClick={onNext}>{t("orchestration.checksNext")}</Button>}
        </>}
      </div>}
    </div>;
}
