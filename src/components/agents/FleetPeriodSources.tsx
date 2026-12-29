import { billingProvider } from "../../lib/orchestration/billingProvider";
import type { Ref } from "react";
import { useT } from "../../lib/i18n";
import { billingCurrency, billingIdentifier } from "../../lib/orchestration/billingTerms";
import { validNano } from "../../lib/orchestration/nanoUsd";
import { fields } from "../../lib/orchestration/workerOperation";
import { usd as decimal } from "./budgetPeriod";

type Dates = { previousStartMs: number; startMs: number; endMs: number };
type Source = Dates & {
  provider: string;
  issuerAlias: string;
  accountAlias: string;
  currency: string;
  planId: string;
  previousRevision: string;
  revision: string;
  turns: number;
  review: string;
  reported: { previousObservedAtMs: number; previousRemainingNano: string; observedAtMs: number; remainingNano: string };
};

export type SourceBoundary = Dates & {
  review: string;
  sources: Source[];
  coverage?: { occurrences: number; turns: number };
};

const alias = (value: unknown) => typeof value === "string" && /^[a-f0-9]{16}$/.test(value);
const revision = (value: unknown) => validNano(value) && value !== "0" && BigInt(value) <= 9223372036854775807n;

export function validSources(offer: SourceBoundary, independent: boolean, expected: number) {
  if (!fields(offer, independent ? 6 : 5) || !Array.isArray(offer.sources)
    || offer.sources.length < 2 || offer.sources.length > 8) return false;
  const origins = new Set<string>();
  const approvals = new Set([offer.review]);
  let previous = "";
  let total = 0;
  for (const row of offer.sources) {
    if (!fields(row, 13) || !billingProvider(row.provider)
      || !alias(row.accountAlias) || row.accountAlias <= previous || !alias(row.issuerAlias)
      || !billingIdentifier(row.planId) || !billingCurrency(row.currency)
      || !revision(row.previousRevision) || !revision(row.revision)
      || !Number.isSafeInteger(row.turns) || row.turns < 1 || row.turns > expected
      || row.previousStartMs !== offer.previousStartMs || row.startMs !== offer.startMs || row.endMs !== offer.endMs
      || typeof row.review !== "string" || !/^[a-f0-9]{64}$/.test(row.review) || approvals.has(row.review)) return false;
    const r = row.reported;
    if (!fields(r, 4) || !validNano(r.remainingNano) || !validNano(r.previousRemainingNano)
      || !Number.isSafeInteger(r.previousObservedAtMs) || r.previousObservedAtMs < row.previousStartMs
      || r.previousObservedAtMs > row.startMs || !Number.isSafeInteger(r.observedAtMs)
      || r.observedAtMs < row.startMs || r.observedAtMs > Date.now() || r.observedAtMs > row.endMs) return false;
    previous = row.accountAlias;
    total += row.turns;
    origins.add(row.provider + "/" + row.issuerAlias);
    approvals.add(row.review);
  }
  return origins.size > 1 && total === expected;
}

export function sourceConsents(offer: SourceBoundary) {
  return offer.sources.map(({ reported: _displayOnly, ...row }) => ({ ...row, confirmed: true }));
}

type Props = {
  offer: SourceBoundary;
  reviews: string[];
  first: Ref<HTMLInputElement>;
  onChange: (reviews: string[]) => void;
};

export function FleetPeriodSources({ offer, reviews, first, onChange }: Props) {
  const t = useT();
  return <fieldset className="space-y-2" data-testid="fleet-period-sources">
    <legend>{t("orchestration.periodSourcesPrompt")}</legend>
    {offer.sources.map((source, index) =>
      <label key={source.review} className="flex min-h-6 items-start gap-2">
        <input ref={index === 0 ? first : undefined} type="checkbox" className="taomni-checkbox"
          data-testid={`fleet-period-source-row-${index + 1}`} checked={reviews.includes(source.review)}
          onChange={(event) => onChange(event.target.checked
            ? [...reviews, source.review] : reviews.filter((review) => review !== source.review))} />
        <span className="min-w-0 break-words">
          <span className="block">{t("orchestration.periodSourcesIdentity", {
            provider: source.provider, issuer: source.issuerAlias, account: source.accountAlias,
          })}</span>
          <span className="block">{source.planId} · {source.currency} · {t("orchestration.periodSharedReports", {
            turns: source.turns, previous: source.previousRevision, current: source.revision,
          })}</span>
          <span className="block tabular-nums">{t("orchestration.periodSourcesReported", {
            previous: source.currency + " " + decimal(source.reported.previousRemainingNano),
            before: new Date(source.reported.previousObservedAtMs).toISOString(),
            current: source.currency + " " + decimal(source.reported.remainingNano),
            at: new Date(source.reported.observedAtMs).toISOString(),
          })}</span>
          <span className="block">{t("orchestration.periodSourcesDates", {
            previous: new Date(source.previousStartMs).toISOString(),
            from: new Date(source.startMs).toISOString(),
            until: new Date(source.endMs).toISOString(),
          })}</span>
        </span>
      </label>)}
    <p role="status" data-testid="fleet-period-source-count">{t("orchestration.periodSourcesCount", {
      checked: reviews.length, total: offer.sources.length,
    })}</p>
  </fieldset>;
}
