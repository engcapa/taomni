import { useId, useLayoutEffect, useRef, useState } from "react";
import { useLocale, useT } from "../../lib/i18n";
import { Button } from "../ui/Button";
import {
  earlierRequest, usd, validEarlierPage,
  type Budget, type EarlierHistory, type HistoryRequest,
} from "./budgetPeriod";

type Props = {
  budget: Budget;
  load: (params: HistoryRequest, accept: (result: EarlierHistory) => void) => Promise<void>;
};

export function FleetBudgetHistory({ budget, load }: Props) {
  const [expanded, setExpanded] = useState(false);
  const [earlier, setEarlier] = useState<EarlierHistory>();
  const [busy, setBusy] = useState(false);
  const heading = useRef<HTMLParagraphElement>(null);
  const origin = useRef<HTMLButtonElement | null>(null);
  const pending = useRef(false);
  const id = useId();
  const t = useT();
  const { locale } = useLocale();
  const page = earlier ?? budget;
  const periods = page.closedPeriods;
  const remaining = page.historyRemainder;
  const request = earlierRequest(budget, page);

  useLayoutEffect(() => {
    const start = origin.current;
    const target = heading.current;
    if (!start || !target) return;
    origin.current = null;
    const doc = target.ownerDocument;
    if (doc.activeElement === start || doc.activeElement === doc.body) target.focus();
  }, [earlier]);

  if (!periods?.length) return null;
  const count = (budget.closedPeriods?.length ?? 0) + (budget.historyRemainder?.periodCount ?? 0);
  const loadEarlier = async (button: HTMLButtonElement) => {
    if (!request || pending.current) return;
    const hadFocus = button.ownerDocument.activeElement === button;
    pending.current = true;
    setBusy(true);
    try {
      await load(request, (result) => {
        if (!validEarlierPage(budget, page, result)) throw new Error(t("orchestration.historyChanged"));
        if (hadFocus) origin.current = button;
        setEarlier(result);
      });
    } finally {
      pending.current = false;
      setBusy(false);
    }
  };
  const rows = periods.map((period) => ({ ...period, current: page.periodAdjustments?.[period.previousResetAtMs] }));
  return <section className="space-y-2">
    <Button data-testid="fleet-budget-closed-toggle" aria-expanded={expanded} aria-controls={id}
      disabled={busy} onClick={() => setExpanded((open) => !open)}>
      {t(expanded ? "orchestration.hideClosedPeriods" : "orchestration.showClosedPeriods", { count })}
    </Button>
    <div id={id} hidden={!expanded} data-testid="fleet-budget-closed" aria-busy={busy}>
      <p ref={heading} tabIndex={-1} className="text-[var(--taomni-text-muted)]" aria-live="polite">
        {t("orchestration.closedPeriodHint", { count: periods.length, remaining: remaining?.periodCount ?? 0 })}
      </p>
      {remaining && remaining.periodCount > 0 && <div data-testid="fleet-budget-history-remainder">
        <p>{t("orchestration.earlierAmounts", { settled: usd(remaining.amounts.settledNano),
          increase: usd(remaining.amounts.increaseNano), credit: usd(remaining.amounts.creditNano) })}</p>
        {(remaining.amounts.reservedNano !== "0" || remaining.amounts.unknownNano !== "0") &&
          <p>{t("orchestration.adjustedHolds", { reserved: usd(remaining.amounts.reservedNano),
            unknown: usd(remaining.amounts.unknownNano) })}</p>}
      </div>}
      <ol className="space-y-2">
        {rows.sort((a, b) => b.previousResetAtMs - a.previousResetAtMs).map((period) => (
          <li key={period.previousResetAtMs} className="break-words border-t border-[var(--taomni-card-border)] pt-2">
            <p>{t("orchestration.closedPeriodEnd", { time: new Date(period.previousResetAtMs).toLocaleString(locale) })}</p>
            <p>{t("orchestration.closedPeriodBalance", {
              limit: usd(period.previousLimitNano), settled: usd(period.closingSettledNano), carry: usd(period.closingLateCarryNano),
            })}</p>
            {period.closingCreditNano === undefined
              ? <p>{t("orchestration.closedReductionsMissing")}</p>
              : period.closingCreditNano !== "0" && <p>{t("orchestration.closedReductions", { credit: usd(period.closingCreditNano) })}</p>}
            {(period.closingReservedNano !== undefined && period.closingUnknownNano !== undefined
              && (period.closingReservedNano !== "0" || period.closingUnknownNano !== "0")) && (
              <p>{t("orchestration.budgetHeldAtClose", {
                reserved: usd(period.closingReservedNano), unknown: usd(period.closingUnknownNano),
              })}</p>
            )}
            {period.current && <>
              <p>{t("orchestration.adjustedPeriod", {
                settled: usd(period.current.settledNano), increase: usd(period.current.increaseNano),
                credit: usd(period.current.creditNano),
              })}</p>
              {(period.current.reservedNano !== "0" || period.current.unknownNano !== "0") &&
                <p>{t("orchestration.adjustedHolds", {
                  reserved: usd(period.current.reservedNano), unknown: usd(period.current.unknownNano),
                })}</p>}
            </>}
            {period.previousWarned80 === true && <p>{t("orchestration.closedPeriodWarning")}</p>}
          </li>
        ))}
      </ol>
      <div className="flex flex-wrap gap-2">
        {earlier && <Button disabled={busy} data-testid="fleet-budget-history-latest" onClick={(event) => {
          origin.current = event.currentTarget;
          setEarlier(undefined);
        }}>{t("orchestration.latestPeriods")}</Button>}
        {request && <Button busy={busy} data-testid="fleet-budget-history-older"
          onClick={(event) => void loadEarlier(event.currentTarget)}>{t("orchestration.earlierPeriods")}</Button>}
      </div>
    </div>
  </section>;
}
