import { useT } from "../../lib/i18n";
import type { CycleReview } from "../../lib/orchestration/sharedCycleCoverage";
import type { RolloverReceipt } from "../../lib/orchestration/periodRollover";
import { usd } from "./budgetPeriod";

type Props = {
  periods: CycleReview[];
  currency: string;
  receipt: RolloverReceipt;
  approved: string[];
  includeSharedCycles: boolean;
  onChange: (approved: string[], includeSharedCycles: boolean) => void;
};

const utc = (time: number) => new Date(time).toISOString();

export function FleetSharedCycles({ periods, currency, receipt, approved, includeSharedCycles, onChange }: Props) {
  const t = useT();
  const money = (value: string) => currency + " " + usd(value);
  return <fieldset data-testid="fleet-account-cycles" className="min-w-0 space-y-2">
    <legend className="font-medium">{t("orchestration.sharedCyclesCount", {
      reports: receipt.reports, shared: receipt.sharedCycles!, versions: receipt.revisions!,
    })}</legend>
    <p className="text-[var(--taomni-text-muted)]">{t("orchestration.sharedCyclesAmounts")}</p>
    {periods.map((period, index) => <div key={period.review} className="space-y-1 break-words">
      <label className="flex min-h-6 items-start gap-2 font-medium">
        <input type="checkbox" checked={approved.includes(period.review)} className="taomni-checkbox"
          data-testid={`fleet-account-cycle-${index + 1}`}
          onChange={(e) => onChange(e.target.checked ? [...approved, period.review]
            : approved.filter((id) => id !== period.review), includeSharedCycles)} />
        {t("orchestration.sharedCycleApproval", { start: utc(period.startMs), end: utc(period.endMs) })}
      </label>
      <ol className="space-y-2">
        {period.portions.map((part) => <li key={part.credentialGeneration} className="space-y-1">
          <p>{t("orchestration.sharedCyclePortion", {
            generation: part.credentialGeneration, first: part.firstRevision, last: part.revision,
            turns: part.turns, net: money(part.netNano), covered: money(part.coveredNano),
          })}</p>
          <p>{t("orchestration.sharedCycleCumulative", { observed: utc(part.observedAtMs), issued: utc(part.issuedAtMs),
            used: money(part.usedNano), remaining: money(part.remainingNano) })}</p>
        </li>)}
      </ol>
    </div>)}
    <label className="flex min-h-6 items-start gap-2">
      <input type="checkbox" checked={includeSharedCycles} className="taomni-checkbox"
        data-testid="fleet-account-cycles-consent" onChange={(e) => onChange(approved, e.target.checked)} />
      {t("orchestration.sharedCyclesConsent")}
    </label>
  </fieldset>;
}
