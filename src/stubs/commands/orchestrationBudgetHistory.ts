// Opt-in renderer fixture. The oldest two periods contain both a late
// increase and a reduction. It never consults a real billing account.
type Fixture = {
  scopeKey: string;
  renewalReview: string;
  resetAtMs: number;
  closedPeriods: {
    previousResetAtMs: number;
    nextResetAtMs: number;
    previousLimitNano: string;
    closingSettledNano: string;
    closingLateCarryNano: string;
  }[];
};

export function projectBudgetHistory(budget: Fixture, params: Record<string, unknown> = {}, closing = false) {
  if (new URLSearchParams(window.location.search).get("earlierPeriods") !== "1"
    || budget.scopeKey !== "run:run-billing-1") return budget;
  const end = Date.UTC(2020, 0, 1);
  const adjusted = Date.UTC(1999, 0, 1);
  const renewed = budget.resetAtMs !== end;
  const older = Array.from({ length: 22 }, (_, i) => {
    const previousResetAtMs = Date.UTC(2019 - i, 0, 1);
    return {
      previousResetAtMs, nextResetAtMs: Date.UTC(2020 - i, 0, 1),
      previousLimitNano: "2000000000", previousWarned80: false,
      closingSettledNano: previousResetAtMs === adjusted ? "1250000000" : "0",
      closingLateCarryNano: "0", closingCreditNano: i === 21 ? undefined : "0",
    };
  });
  const records = renewed ? [{ ...budget.closedPeriods[0], closingCreditNano: "250000000" }, ...older] : older;
  const zero = { settledNano: "0", increaseNano: "0", creditNano: "0", reservedNano: "0", unknownNano: "0" };
  const corrections = { ...zero, settledNano: "1500000000", increaseNano: renewed ? "0" : "500000000",
    creditNano: renewed ? "0" : "250000000" };
  const earlier = "historyBeforeMs" in params;
  if (earlier && (params.historyReview !== budget.renewalReview
    || params.historyBeforeMs !== records[19].previousResetAtMs)) return;
  const closedPeriods = earlier ? records.slice(20) : records.slice(0, 20);
  const periodAdjustments = Object.fromEntries(closedPeriods.map(({ previousResetAtMs: ms }) => [
    ms, ms === adjusted ? corrections : ms === end ? { ...zero, settledNano: "1000000000" } : zero,
  ]));
  // Change only the response to the write. A separate status read still
  // returns the original per-period figures for the newly closed budget.
  const shift = closing && renewed && !earlier && new URLSearchParams(location.search).get("equalTotal") === "1";
  if (shift) periodAdjustments[closedPeriods[1].previousResetAtMs] = { ...zero, settledNano: "1" };
  const amounts = shift ? { ...corrections, settledNano: "1499999999" } : corrections;
  return {
    ...(earlier ? params : budget), closedPeriods, periodAdjustments,
    historyRemainder: earlier ? { periodCount: 0, amounts: zero } : { periodCount: records.length - 20, amounts },
  };
}
