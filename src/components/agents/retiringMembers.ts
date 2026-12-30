import type { useT } from "../../lib/i18n";
import { departures, originalPayers, type IndependentEvidence, type UnusedAccount } from "../../lib/orchestration/independentPeriods";
import { usd } from "./budgetPeriod";

type Translate = ReturnType<typeof useT>;

// Reuse the exact history in the comparison, each checkbox and the final
// owner dialog. Closing payments and historical payments stay separate.
export function retirementSummary(t: Translate, evidence: IndependentEvidence) {
  const rows = departures(evidence);
  if (!rows?.length) return "";
  if (evidence.lapsedAccounts) {
    return t("orchestration.lapsedVerified", {
      count: originalPayers(evidence)!, paid: evidence.accounts.length,
      expired: rows.filter((r) => r.lapsed).length, review: evidence.previousFunding!,
    });
  }
  return t(evidence.inactiveAccounts ? "orchestration.inactiveVerified" : "orchestration.unusedVerified", {
    count: originalPayers(evidence)!, paid: evidence.accounts.length, unused: rows.length, review: evidence.previousFunding!,
  });
}

export function retiringMember(t: Translate, account: UnusedAccount, end: string) {
  const details = { provider: account.provider, account: account.accountAlias, issuer: account.issuerAlias,
    amount: usd(account.limitNano), end };
  const prior = account.earlier;
  if (account.lapsed) {
    return prior ? t("orchestration.lapsedPaid", {
      ...details, settled: usd(prior.settledNano), remaining: usd(prior.remainingNano),
      turns: prior.turns, periods: prior.periods,
    }) : t("orchestration.lapsedUnused", details);
  }
  return prior ? t("orchestration.inactiveMember", {
    ...details, settled: usd(prior.settledNano), remaining: usd(prior.remainingNano),
    turns: prior.turns, periods: prior.periods,
  }) : t("orchestration.unusedMember", details);
}
