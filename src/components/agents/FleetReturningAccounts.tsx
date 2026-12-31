import { useT } from "../../lib/i18n";
import { returnCapacity, returningAliases, type RestrictedReview } from "../../lib/orchestration/restrictedRenewal";
import { Button } from "../ui/Button";
import { usd } from "./budgetPeriod";

type Props = {
  offer: RestrictedReview;
  omitted: string[];
  change: (omitted: string[]) => void;
  review: (names: string[]) => void;
};

export function FleetReturningAccounts({ offer, omitted, change, review }: Props) {
  const t = useT();
  const selected = returningAliases(offer).filter((name) => !omitted.includes(name));
  const available = returnCapacity(offer, selected);
  const enough = selected.length > 0 && available >= BigInt(offer.terms.limitNano);
  const rows = offer.consents.flatMap((row) =>
    row.type === "readmit" || row.type === "readmitInactive" ? [row.original] : []);
  return <fieldset className="min-w-0 space-y-2">
    <legend className="font-medium">{t("orchestration.limitedChooseReturns")}</legend>
    <p>{t("orchestration.limitedChooseHint")}</p>
    {rows.map((row, i) => <label key={row.accountAlias} className="flex min-h-6 items-start gap-2">
      <input type="checkbox" className="taomni-checkbox" data-testid={`fleet-omit-return-${i + 1}`}
        checked={omitted.includes(row.accountAlias)} onChange={(e) => change(e.target.checked
          ? [...omitted, row.accountAlias] : omitted.filter((key) => key !== row.accountAlias))} />
      {t("orchestration.limitedOmitReturn", { provider: row.provider, account: row.accountAlias,
        issuer: row.issuerAlias, amount: usd(row.earlier?.remainingNano ?? row.limitNano) })}
    </label>)}
    <p role="status" data-testid="fleet-return-capacity">
      {t(omitted.length ? "orchestration.limitedChosenCapacity" : "orchestration.limitedFullCapacity", {
        amount: usd(available.toString()),
      })}
      {!enough && <> {t("orchestration.limitedChooseMore")}</>}
    </p>
    {omitted.length > 0 && <Button data-testid="fleet-check-returns" disabled={!enough}
      onClick={() => review(selected)}>{t("orchestration.limitedCheckReturns")}</Button>}
  </fieldset>;
}
