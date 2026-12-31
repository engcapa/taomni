import { useT } from "../../lib/i18n";
import type { FundedLogin } from "../../lib/orchestration/accountRotationCoverage";
import type { CycleReview } from "../../lib/orchestration/sharedCycleCoverage";
import { usd } from "./budgetPeriod";

type Props = {
  logins: FundedLogin[];
  cycles?: CycleReview[];
  currency: string;
  reports: { startMs: number; endMs: number }[];
  approved: string[];
  allRotations: boolean;
  onChange: (approved: string[], allRotations: boolean) => void;
};

const utc = (time: number) => new Date(time).toISOString();

export function FleetLoginRotations({ logins, cycles, currency, reports, approved, allRotations, onChange }: Props) {
  const t = useT();
  const hasIdle = logins.some((row) => row.localIdle);
  const amount = (nano: string) => currency + " " + usd(nano);
  const periods = (index: number) => {
    if (cycles) {
      const login = logins[index].credentialGeneration;
      const funded = cycles.filter((row) => row.portions.some((point) => point.credentialGeneration === login));
      return t("orchestration.fundedLoginPeriods", {
        start: utc(funded[0].startMs), end: utc(funded[funded.length - 1].endMs),
      });
    }
    const from = logins.slice(0, index).reduce((total, row) => total + row.reports, 0);
    const last = from + logins[index].reports - 1;
    return t("orchestration.fundedLoginPeriods", {
      start: utc(reports[from].startMs), end: utc(reports[last].endMs),
    });
  };
  return <fieldset data-testid="fleet-account-logins" className="min-w-0 space-y-2">
    <legend className="font-medium">{t(hasIdle ? "orchestration.reviewedLogins" : "orchestration.fundedLogins", { count: logins.length })}</legend>
    {logins.map((record, index) => <label key={record.review} className="flex min-h-6 items-start gap-2">
      <input type="checkbox" className="taomni-checkbox" checked={approved.includes(record.review)}
        data-testid={`fleet-account-login-${index + 1}`}
        onChange={(event) => onChange(event.target.checked ? [...approved, record.review]
          : approved.filter((digest) => digest !== record.review), allRotations)} />
      <span className="min-w-0 space-y-1 break-words">
        <span className="block font-medium">
          {t(record.active ? "orchestration.fundedLoginCurrent" : "orchestration.fundedLoginEarlier", {
            generation: record.credentialGeneration,
          })}
        </span>
        {record.scheduledAtMs !== null && record.activatedAtMs !== null && <span className="block">
          {t("orchestration.fundedLoginChange", { scheduled: utc(record.scheduledAtMs), activated: utc(record.activatedAtMs) })}
        </span>}
        {record.approvedStartMs !== undefined && <span className="block">
          {t("orchestration.fundedLoginApprovedStart", { start: utc(record.approvedStartMs) })}
        </span>}
        {record.seriesApproval && <span className="block">
          {t("orchestration.fundedSeriesOriginal", {
            time: utc(record.seriesApproval.approvedAtMs),
            number: record.seriesApproval.position,
            total: record.seriesApproval.total,
          })}
        </span>}
        {record.active && record.seriesApproval && record.seriesApproval.position < record.seriesApproval.total
          && <span className="block font-medium">
            {t("orchestration.fundedSeriesRemaining", {
              remaining: record.seriesApproval.total - record.seriesApproval.position, end: utc(record.expiresAtMs),
            })}
          </span>}
        {record.localIdle ? <span className="block font-medium" data-testid={`fleet-local-idle-${index + 1}`}>
          {t("orchestration.loginIdleReview", { end: utc(record.expiresAtMs), count: record.otherClaims })}
        </span> : <>
          <span className="block">
            {t("orchestration.fundedLoginWindow", {
              first: utc(record.firstUseMs), last: utc(record.lastEvidenceMs), end: utc(record.expiresAtMs),
            })}
          </span>
          <span className="block">{periods(index)}</span>
          <span className="block">
            {t(cycles ? "orchestration.sharedCycleLoginAmounts" : "orchestration.fundedLoginAmounts", {
              dispatches: record.dispatches, turns: record.turns, reports: record.reports,
              net: amount(record.netNano), covered: amount(record.coveredNano),
            })}
          </span>
        </>}
      </span>
    </label>)}
    <label className="flex min-h-6 items-start gap-2">
      <input type="checkbox" className="taomni-checkbox" checked={allRotations} data-testid="fleet-account-logins-consent"
        onChange={(event) => onChange(approved, event.target.checked)} />
      {t(hasIdle ? "orchestration.loginIdleConsent" : cycles ? "orchestration.sharedCycleLoginConsent" : "orchestration.fundedLoginConsent")}
    </label>
  </fieldset>;
}
