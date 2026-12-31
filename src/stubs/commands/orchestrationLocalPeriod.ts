import type { LocalOffer, LocalTerms } from "../../lib/orchestration/periodRollover";
import type { BillingWindow, WindowComparison } from "../../lib/orchestration/periodWindows";

type Scan = { accountScope?: true; allRuns?: true; allProjects?: true; allRotations?: true; includeIdleWindows?: true; includeSharedCycles?: true; turns: number; ticket: string; scopeKey: string; target: Record<string, unknown> };

export const localMode = () => new URLSearchParams(window.location.search).get("localPeriod");

export function localScopes(operation: Record<string, unknown>, mode: string | null) {
  const multiple = !!mode?.startsWith("runs-projects");
  const changed = !!mode?.startsWith("runs-projects-rotations");
  const together = !!mode?.startsWith("runs-projects-rotations-cycles");
  const idle = changed && operation.type === "beginAccountIdleWindows" && operation.includeIdleWindows === true
    && typeof operation.includeSharedCycles === "boolean" && new URLSearchParams(location.search).has("fleetIdle");
  if (!idle && "includeIdleWindows" in operation) throw new Error();
  const split = together && (idle || operation.type === "beginAccountSharedCycles") && operation.includeSharedCycles === true;
  if (!split && "includeSharedCycles" in operation && !(idle && operation.includeSharedCycles === false)) throw new Error();
  const rotations = changed && (idle || split || operation.type === "beginAccountProjectRotations")
    && operation.allRotations === true && operation.allProjects === true;
  if (!rotations && "allRotations" in operation) throw new Error();
  const projects = rotations || (multiple && operation.type === "beginAccountProjects" && operation.allProjects === true);
  if (!projects && "allProjects" in operation) throw new Error();
  const shared = projects || (!!mode?.startsWith("runs") && operation.type === "beginAccountRuns");
  const account = shared || (!!mode && operation.type === "beginAccount");
  return { multiple, changed, together, idle, split, rotations, projects, shared, account };
}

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
  if (scan.includeSharedCycles) {
    return { accounts: 1, occurrences: null, windows: [{ ...second, turns: scan.turns, startMs: Date.UTC(2019, 11, 1) }] };
  }
  if (scan.allRotations) {
    const transition = Date.UTC(2019, 11, 15);
    return { accounts: 1, occurrences: null, windows: [
      { ...second, turns: scan.turns - 1, startMs: Date.UTC(2019, 11, 1), endMs: transition,
        observedAtMs: Date.UTC(2019, 11, 14), grossNano: "1500000000", discountNano: "99999999",
        netNano: "1000000000", throughReportNano: "400000001", usedNano: "400000001", grantedNano: "900000001" },
      { ...second, turns: 1, held: 0, startMs: transition, grossNano: "450000000", discountNano: "100000001",
        netNano: "249999999", throughReportNano: "100000000", usedNano: "100000000", grantedNano: "600000000" },
    ] };
  }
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
  const retired = Date.UTC(2019, 11, 14);
  const approved = new URLSearchParams(window.location.search).get("approvedWindow");
  const pending = approved === "series" || approved === "altered" || approved === "complete";
  const logins: LocalOffer["logins"] = scan.allRotations ? [
    { credentialGeneration: "3", active: false, scheduledAtMs: null, activatedAtMs: null,
      expiresAtMs: Date.UTC(2019, 11, 15), firstUseMs: Date.UTC(2019, 11, 3),
      lastEvidenceMs: scan.includeSharedCycles ? retired + 1000 : accounts[0].reports[0].issuedAtMs, turns: scan.turns - 1, dispatches: 1, reports: 1,
      netNano: "1000000000", coveredNano: "400000001", review: key + "5".repeat(32) },
    { credentialGeneration: "4", active: true, scheduledAtMs: Date.UTC(2019, 11, 12),
      ...(pending ? { seriesApproval: {
        position: approved === "complete" ? 2 : 1, total: 2,
        approvedAtMs: Date.UTC(2019, 11, approved === "complete" ? 1 : 12) + (approved === "altered" ? 1 : 0),
      } } : {}),
      ...(approved ? { approvedStartMs: Date.UTC(2019, 11, 15) + (approved === "shifted" ? 1 : 0) } : {}),
      activatedAtMs: Date.UTC(2019, 11, 15) + 1000, expiresAtMs: Date.UTC(2099, 1, 1),
      firstUseMs: Date.UTC(2019, 11, 20), lastEvidenceMs: accounts[scan.includeSharedCycles ? 0 : 1].reports[1].issuedAtMs,
      turns: 1, dispatches: 1, reports: 2, netNano: "249999999", coveredNano: "100000000", review: key + "6".repeat(32) },
  ] : undefined;
  let cycleReviews: LocalOffer["cycleReviews"];
  if (logins && scan.includeSharedCycles) {
    const [period, next] = accounts[0].reports;
    next.usedNano = "0";
    next.remainingNano = next.grantedNano;
    cycleReviews = [
      { startMs: period.startMs, endMs: period.endMs, review: key + "a".repeat(32), portions: [
        { credentialGeneration: "3", firstRevision: "1", revision: "3", observedAtMs: retired, issuedAtMs: retired + 1000,
          turns: scan.turns - 1, netNano: "1000000000", coveredNano: "400000001", usedNano: "400000001", remainingNano: "600000000" },
        { credentialGeneration: "4", firstRevision: "4", revision: period.revision, observedAtMs: period.observedAtMs, issuedAtMs: period.issuedAtMs,
          turns: 1, netNano: "249999999", coveredNano: "100000000", usedNano: period.usedNano, remainingNano: period.remainingNano },
      ] },
      { startMs: next.startMs, endMs: next.endMs, review: key + "b".repeat(32), portions: [
        { credentialGeneration: "4", firstRevision: "1", revision: next.revision, observedAtMs: next.observedAtMs, issuedAtMs: next.issuedAtMs,
          turns: 0, netNano: "0", coveredNano: "0", usedNano: "0", remainingNano: next.remainingNano },
      ] },
    ];
  } else if (logins) {
    const successor = accounts.pop()!;
    successor.reports[1].endMs = Date.UTC(2099, 0, 1);
    accounts[0].reports.splice(1, 1, ...successor.reports);
  }
  if (scan.includeIdleWindows && logins) {
    const approvedAtMs = Date.UTC(2019, 11, 12);
    const start = logins[0].expiresAtMs;
    const expires = Date.UTC(2019, 11, 18);
    Object.assign(logins[1], { credentialGeneration: "5", scheduledAtMs: start + 1000, approvedStartMs: expires,
      activatedAtMs: expires + 1000, seriesApproval: { position: 2, total: 2, approvedAtMs } });
    logins.splice(1, 0, {
      credentialGeneration: "4", localIdle: true, otherClaims: scan.includeSharedCycles ? 2 : 0, active: false, scheduledAtMs: approvedAtMs, approvedStartMs: start,
      activatedAtMs: start + 1000, expiresAtMs: expires, seriesApproval: { position: 1, total: 2, approvedAtMs },
      firstUseMs: null, lastEvidenceMs: null, turns: 0, dispatches: 0, reports: 0,
      netNano: null, coveredNano: null, review: key + "c".repeat(32),
    });
    for (const part of cycleReviews?.flatMap((cycle) => cycle.portions) ?? []) {
      if (part.credentialGeneration === "4") part.credentialGeneration = "5";
    }
  }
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
  const receipt = { ...(scan.includeIdleWindows ? { idleWindows: 1 } : {}),
    ...(cycleReviews ? { sharedCycles: 1, revisions: 9 } : {}), ...(logins ? { logins: logins.length } : {}), ...(projects ? { projects: projects.length } : {}), ...(runs ? { runs: runs.length } : {}), ...(scan.accountScope ? { accountScope: true as const } : {}),
    review, turns: scan.turns, accounts: accounts.length, reports: accounts.reduce((sum, row) => sum + row.reports.length, 0), held: terms.carryReview ? 2 : 0,
    resetAtMs: terms.resetAtMs, limitNano: terms.limitNano };
  return { review, terms: { ...terms }, comparison, accounts, receipt, ...(cycleReviews ? { cycleReviews } : {}), ...(logins ? { logins } : {}), ...(projects ? { projects } : {}), ...(runs ? { runs } : {}) };
}

export function confirmLocal(scan: Scan, signed: Record<string, unknown>, terms: LocalTerms) {
  const { review, comparison, accounts, runs, projects, logins, cycleReviews } = localExample(scan, terms);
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
    ...(scan.includeIdleWindows ? { includeIdleWindows: true } : {}),
    ...(logins ? { allRotations: true, rotationConsents: logins.map((row) => ({
      credentialGeneration: row.credentialGeneration, review: row.review, confirmed: true,
      ...(row.approvedStartMs !== undefined ? { approvedStartMs: row.approvedStartMs } : {}),
      ...(row.seriesApproval ? { seriesApproval: row.seriesApproval } : {}), ...(row.localIdle ? { localIdle: true, otherClaims: row.otherClaims } : {}),
    })) } : {}),
    ...(cycleReviews ? { includeSharedCycles: true, cycleConsents: cycleReviews.map(({ startMs, endMs, review }) => ({
      startMs, endMs, review, confirmed: true,
    })) } : {}),
    review, confirmed: true, batch: { ticket: scan.ticket, turns: scan.turns }, localPeriod: terms,
    accountConsents: accounts.map(({ accountAlias, review: digest }) => ({ accountAlias, review: digest, confirmed: true })),
    ...(terms.carryReview ? { carryConfirmed: true } : {}),
  };
  return JSON.stringify(expected) === JSON.stringify(signed);
}
