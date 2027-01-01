import { getLocale, useT } from "../../lib/i18n";
import type { WindowFilter, WindowSelection } from "../../lib/orchestration/accountPriceWindows";
import { usd as decimal } from "./budgetPeriod";

export function signedDelta(debit: string, reference: string) {
  const delta = BigInt(debit) - BigInt(reference);
  if (delta === 0n) return "0";
  return delta > 0n ? "+" + decimal(delta.toString()) : "-" + decimal((-delta).toString());
}

const labels = {
  all: "orchestration.pageWindowAll",
  split: "orchestration.pageWindowSplit",
  unused: "orchestration.pageWindowUnused",
  issuer: "orchestration.pageWindowIssuer",
  chain: "orchestration.pageWindowChain",
} as const;

type Props = {
  selection: WindowSelection;
  choice: WindowFilter;
  choose: (value: WindowFilter) => void;
  offset: number;
};

export function FleetResponseWindows({ selection, choice, choose, offset }: Props) {
  const t = useT();
  const { options, counts, lines, windows, estimate, logged, comparison, compared } = selection;
  if (options.length < 2) return null;
  return <>
    <label className="block">
      <span>{t("orchestration.pageWindowFilter")}</span>
      <select data-testid="fleet-login-window-filter" value={choice} className="taomni-input w-full"
        onChange={(event) => {
          const value = options.find((key) => key === event.target.value);
          if (value) choose(value);
        }}>
        {options.map((key) => (
          <option key={key} value={key}>{t(labels[key], { count: counts[key] })}</option>
        ))}
      </select>
    </label>
    {choice !== "all" && <div role="status" data-testid="fleet-login-window-summary"
      className="space-y-1 break-words border-l-2 border-[var(--taomni-card-border)] pl-2 tabular-nums">
      {!lines.length ? <p>{t("orchestration.pageWindowNone")}</p> : <>
        <p className="font-medium">{t("orchestration.pageWindowTotals", { turns: lines.length, windows })}</p>
        {estimate.requests > 0 && <p>{t("orchestration.pageWindowProvisional", {
          requests: estimate.requests, amount: decimal(String(estimate.reference)),
        })}</p>}
        {logged.requests > 0 && <p>{t("orchestration.pageWindowLogged", {
          requests: logged.requests, amount: decimal(String(logged.reference)),
        })}</p>}
        <ul>{lines.map((line) => <li key={line.index}>
          {t(line.unlogged ? "orchestration.pageWindowEstimate" : "orchestration.pageWindowReference", {
            turn: offset + line.index + 1, windows: line.positions.join(getLocale() === "zh-CN" ? "、" : ", "),
            requests: line.requests, amount: decimal(line.reference),
          })}
        </li>)}</ul>
        {comparison && <>
          <p>{t("orchestration.pageWindowSigned", {
            count: compared, reference: decimal(comparison.reference), debit: decimal(comparison.debit),
          })}</p>
          <p>{t("orchestration.pageWindowDelta", {
            difference: signedDelta(comparison.debit, comparison.reference),
          })}</p>
          <p>{t("orchestration.pageDifferences", {
            above: comparison.above, below: comparison.below, equal: compared - comparison.above - comparison.below,
          })}</p>
        </>}
        <p className="text-[var(--taomni-text-muted)]">{t("orchestration.pageWindowNote")}</p>
      </>}
    </div>}
  </>;
}
