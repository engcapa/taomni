import { useId, useState } from "react";
import { useT } from "../../lib/i18n";
import { Button } from "../ui/Button";
import { usd, type Budget, type ClosedBudgetPeriod } from "./budgetPeriod";

export function FleetBudgetHistory({ periods, adjustments }: {
  periods?: ClosedBudgetPeriod[];
  adjustments?: Budget["periodAdjustments"];
}) {
  const [expanded, setExpanded] = useState(false);
  const id = useId();
  const t = useT();
  if (!periods?.length) return null;

  const rows = periods.map((period) => ({ ...period, current: adjustments?.[period.previousResetAtMs] }));
  return <section className="space-y-2">
    <Button data-testid="fleet-budget-closed-toggle" aria-expanded={expanded} aria-controls={id}
      onClick={() => setExpanded((open) => !open)}>
      {t(expanded ? "orchestration.hideClosedPeriods" : "orchestration.showClosedPeriods", { count: periods.length })}
    </Button>
    <div id={id} hidden={!expanded} data-testid="fleet-budget-closed">
      <p className="text-[var(--taomni-text-muted)]">{t("orchestration.closedPeriodHint")}</p>
      <ol className="space-y-2">
        {rows.sort((a, b) => b.previousResetAtMs - a.previousResetAtMs).map((period) => (
          <li key={period.previousResetAtMs} className="break-words border-t border-[var(--taomni-card-border)] pt-2">
            <p>{t("orchestration.closedPeriodEnd", { time: new Date(period.previousResetAtMs).toLocaleString() })}</p>
            <p>{t("orchestration.closedPeriodBalance", {
              limit: usd(period.previousLimitNano), settled: usd(period.closingSettledNano), carry: usd(period.closingLateCarryNano),
            })}</p>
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
    </div>
  </section>;
}
