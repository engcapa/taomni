import type { useT } from "../../lib/i18n";
import type { Rebuild, RestrictedReview } from "../../lib/orchestration/restrictedRenewal";

const time = (ms: number) => new Date(ms).toISOString();

// The review and its final dialog share this exact chronology. After a
// narrower choice, every retained candidate still carries the full history.
export function describePriorReturns(
  t: ReturnType<typeof useT>,
  selected?: Rebuild,
  offer?: RestrictedReview,
) {
  const timeline = offer?.consents.flatMap((item) =>
    item.type === "readmit" || item.type === "readmitInactive" ? [item.original.reduction?.periods] : [])[0];
  const changes = timeline ? timeline.map((step, index) =>
    t(step.rejoined || step.pastReturns ? "orchestration.limitedRejoinedChange"
      : step.after === step.before ? "orchestration.limitedPeriodSame" : "orchestration.limitedPeriodChange", {
      step: index + 1, close: time(step.closedAtMs), approved: time(step.approvedAtMs),
      before: step.before, after: step.after,
      accounts: step.pastReturns?.map((row) => row.latestExit
        ? t("orchestration.limitedAbsentMember", { name: row.accountAlias, step: row.leftStepsBack, latest: row.latestExit })
        : t("orchestration.limitedActiveMember", { name: row.accountAlias, step: row.leftStepsBack })
      ).join(", ") ?? step.rejoined?.map((row) => t("orchestration.limitedRejoinedMember", {
        name: row.accountAlias, step: row.leftStepsBack,
      })).join(", ") ?? "",
    })).join(" ") : selected?.reductions ? t("orchestration.limitedReductionSummary", {
    count: selected.reductions,
  }) : "";
  const gap = selected?.singleGapPeriods ?? selected?.replacementGapPeriods;
  if (gap) {
    return t("orchestration.limitedSingleGapSummary", { count: gap }) + " " + changes;
  }
  if (selected?.repeatedPeriods && offer && !offer.parent && offer.consents.length === selected.evidence.accounts.length + 1) {
    return t("orchestration.limitedRepeatedLastSummary", { count: selected.repeatedPeriods }) + " " + changes;
  }
  if (selected?.staggeredPeriods) {
    return t("orchestration.limitedStaggeredSummary", { count: selected.staggeredPeriods }) + " " + changes;
  }
  if (selected?.replacementRemainingPeriods) {
    return t("orchestration.limitedReplacementRemainingSummary", { count: selected.replacementRemainingPeriods }) + " " + changes;
  }
  if (selected?.remainingPeriods) {
    return t("orchestration.limitedRemainingSummary", { count: selected.remainingPeriods }) + " " + changes;
  }
  return selected?.absentPeriods
    ? t("orchestration.limitedAbsentSummary", { count: selected.absentPeriods }) + " " + changes
    : changes;
}
