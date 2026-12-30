import { useState } from "react";
import { useT } from "../../lib/i18n";
import type { Catalog, NextWindow } from "../../lib/orchestration/providerAccounts";
import { Button } from "../ui/Button";

type Props = {
  report: Catalog;
  expired: boolean;
  describe: (row: NextWindow) => string;
  decide: (rows: NextWindow[], cancel: boolean) => void;
};

export function FleetProviderSeries({ report, expired, describe, decide }: Props) {
  const t = useT();
  const [count, setCount] = useState(0);
  const scheduled = report.rotation?.series;
  if (scheduled) {
    return <section className="min-w-0 space-y-2 break-words" data-testid="fleet-login-series-scheduled">
      <p>{t("orchestration.loginSeriesScheduled", { count: scheduled.windows.length,
        at: new Date(scheduled.approvedAtMs).toISOString() })}</p>
      <ol className="list-decimal space-y-1 ps-5">
        {scheduled.windows.map((window) => <li key={window.slotRef}>{describe(window)}</li>)}
      </ol>
      <p role={scheduled.verified ? "status" : "alert"} data-testid="fleet-login-series-health">
        {t(scheduled.verified ? "orchestration.loginSeriesVerify" : "orchestration.loginSeriesChanged")}
      </p>
      <Button data-testid="fleet-login-series-cancel" onClick={() => decide(scheduled.windows, true)}>
        {t("orchestration.loginSeriesCancel")}
      </Button>
    </section>;
  }
  const rows = report.windowSeries;
  if (!rows || report.rotation) return null;
  return <fieldset disabled={expired} className="min-w-0 space-y-2 break-words" data-testid="fleet-login-series">
    <legend className="font-medium">{t("orchestration.loginSeriesTitle")}</legend>
    <p>{t("orchestration.loginSeriesHelp")}</p>
    {rows.map((row, index) => <label className="flex min-h-6 items-start gap-2" key={row.slotRef}>
      <input type="checkbox" className="taomni-checkbox" checked={index < count} disabled={index > count}
        data-testid={`fleet-login-series-row-${index + 1}`}
        onChange={(event) => setCount(event.target.checked ? index + 1 : index)} />
      <span className="min-w-0 break-words">{describe(row)}</span>
    </label>)}
    <p role="status" data-testid="fleet-login-series-count">
      {t("orchestration.loginSeriesCount", { count, total: rows.length })}
    </p>
    <Button data-testid="fleet-login-series-approve" disabled={count < 2}
      onClick={() => decide(rows.slice(0, count), false)}>{t("orchestration.loginSeriesReview")}</Button>
  </fieldset>;
}
