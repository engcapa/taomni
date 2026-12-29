import type { LocalOffer, LocalTerms } from "../../lib/orchestration/periodRollover";
import type { BillingWindow, WindowComparison } from "../../lib/orchestration/periodWindows";

type Scan = { accountScope?: true; allRuns?: true; allProjects?: true; turns: number; ticket: string; scopeKey: string; target: Record<string, unknown> };

export const localMode = () => new URLSearchParams(window.location.search).get("localPeriod");

// Browser-only examples. Dates and balances are deliberately independent.
export function localWindows(scan: Scan): WindowComparison {
  const held = new URLSearchParams(window.location.search).get("pendingTurns") === "1";
  const trigger = !!scan.target.trigger;
  const before: BillingWindow = {
    provider: "claude-code", issuerAlias: "a".repeat(16), accountAlias: "1".repeat(16),
    planId: "monthly", currency: "USD", revision: "3", turns: trigger ? 61 : 1,
    held: 0, unmatched: 0, newer: 0, afterReset: 0,
    startMs: Date.UTC(2019, 11, 1), endMs: Date.UTC(2019, 11, 25), observedAtMs: Date.UTC(2019, 11, 24),
    grossNano: "1500000000", discountNano: "125000000", netNano: "1000000000",
    throughReportNano: "375000000", afterReportNano: "0",
    usedNano: "500000000", remainingNano: "100000000", grantedNano: "600000000",
    comparison: "reportHigher", differenceNano: "125000000",
  };
  const second: BillingWindow = {
    ...before, issuerAlias: "b".repeat(16), accountAlias: "e".repeat(16),
    provider: trigger ? "claude-code" : "codex", currency: "EUR", planId: "studio",
    turns: scan.turns - before.turns, held: held ? 2 : 0, revision: "7",
    startMs: Date.UTC(2019, 11, 9), endMs: Date.UTC(2020, 0, 9), observedAtMs: Date.UTC(2020, 0, 2),
    grossNano: "2000000000", discountNano: "250000000", netNano: "1249999999",
    throughReportNano: "500000001", usedNano: "500000001", remainingNano: "500000000", grantedNano: "1000000001",
    comparison: "equal", differenceNano: "0",
  };
  if (scan.accountScope) {
    return { accounts: 1, occurrences: null, windows: [{ ...second, turns: scan.turns }] };
  }
  return { accounts: 2, occurrences: trigger ? 21 : null, windows: [before, second] };
}

export function localExample(scan: Scan, terms: LocalTerms): LocalOffer {
  const key = scan.ticket.replaceAll("-", "");
  const review = key.repeat(2);
  const comparison = localWindows(scan);
  const accounts = comparison.windows.map((row, index) => {
    const { accountAlias, provider, issuerAlias, planId, currency, startMs, endMs,
      grantedNano, usedNano, remainingNano, observedAtMs, revision } = row;
    const next = endMs + 60000;
    return {
      accountAlias, provider, issuerAlias, planId, currency, review: key + String(index + 1).repeat(32),
      reports: [
        { startMs, endMs, grantedNano, usedNano, remainingNano, observedAtMs, issuedAtMs: observedAtMs + 1000, revision },
        { startMs: endMs, endMs: Date.UTC(2099, 0, 1 + index), observedAtMs: next, issuedAtMs: next + 1000, revision: "2",
          grantedNano: "950000000", usedNano: "250000000", remainingNano: "700000000" },
      ],
    };
  });
  const first = "2".repeat(16);
  const second = "9".repeat(16);
  const projects = scan.allProjects ? [
    { projectAlias: first, runs: 1, turns: scan.turns - 1, netNano: "1000000000",
      coveredNano: "400000001", review: key + "3".repeat(32) },
    { projectAlias: second, runs: 1, turns: 1, netNano: "249999999",
      coveredNano: "100000000", review: key + "4".repeat(32) },
  ] : undefined;
  const runs = scan.allRuns ? [
    { ...(projects ? { projectAlias: first, leadAgent: "claude-code" as const } : {}), runId: "run-billing-1", state: "active" as const, turns: scan.turns - 1, netNano: "1000000000",
      coveredNano: "400000001", review: key + "7".repeat(32) },
    { ...(projects ? { projectAlias: second, leadAgent: "codex" as const } : {}), runId: "run-billing-2", state: "settled" as const, turns: 1, netNano: "249999999",
      coveredNano: "100000000", review: key + "8".repeat(32) },
  ] : undefined;
  const receipt = { ...(projects ? { projects: projects.length } : {}), ...(runs ? { runs: runs.length } : {}), ...(scan.accountScope ? { accountScope: true as const } : {}),
    review, turns: scan.turns, accounts: accounts.length, reports: accounts.length * 2, held: terms.carryReview ? 2 : 0,
    resetAtMs: terms.resetAtMs, limitNano: terms.limitNano };
  return { review, terms: { ...terms }, comparison, accounts, receipt, ...(projects ? { projects } : {}), ...(runs ? { runs } : {}) };
}

export function confirmLocal(scan: Scan, signed: Record<string, unknown>, terms: LocalTerms) {
  const { review, comparison, accounts, runs, projects } = localExample(scan, terms);
  const target = scan.target;
  const expected = {
    ...target, ...(target.trigger ? { coverage: { occurrences: comparison.occurrences, turns: scan.turns } } : {}),
    ...(scan.accountScope ? { accountScope: true } : {}),
    ...(runs ? { allRuns: true, runConsents: runs.map((row) => ({
      runId: row.runId, review: row.review, confirmed: true,
      ...(projects ? { projectAlias: row.projectAlias, leadAgent: row.leadAgent } : {}),
    })) } : {}),
    ...(projects ? { allProjects: true, projectConsents: projects.map((row) => ({
      projectAlias: row.projectAlias, review: row.review, confirmed: true,
    })) } : {}),
    review, confirmed: true, batch: { ticket: scan.ticket, turns: scan.turns }, localPeriod: terms,
    accountConsents: accounts.map(({ accountAlias, review: digest }) => ({ accountAlias, review: digest, confirmed: true })),
    ...(terms.carryReview ? { carryConfirmed: true } : {}),
  };
  return JSON.stringify(expected) === JSON.stringify(signed);
}
