// Browser-only sample data. The all-zero example signature cannot authorize
// an import through the native command. No credentials or file reads.
import { personalLimitFixture } from "./orchestrationIndependent";
import { cycleExample, periodExample, periodWindowExample, independentExample, restrictedExample } from "./orchestrationBudget";
import type { Balance, Detail, ReportReview, ReportSource, Review } from "../../lib/orchestration/subscriptionBalance";

const initial: Balance = {
  cycleRef: "332fb8ecd47d1855d16372f779a7b6bfcea6a6d4f1c55e75bcf3f9f182abd014",
  provider: "codex", accountAlias: "81aa2ea149653e14", planId: "example-plan", revision: "1",
  currency: "EUR", cycleStartMs: 1796083200000, cycleEndMs: 1798761600000,
  observedAtMs: 1797897600000, issuedAtMs: 1797897660000,
  grantedNano: "10000000000", usedNano: "2000000000", remainingNano: "8000000000",
};
const updated: Balance = {
  ...initial, revision: "2", usedNano: "2500000001", remainingNano: "7499999999",
  observedAtMs: 1797984000000, issuedAtMs: 1797984060000,
};
const detail: Detail = {
  status: "verified", turns: 2, held: 1, newer: 1, coveredNano: "3000000000", aboveReported: true,
};
const pending = new WeakMap<object, Review>();
const saved = new WeakSet<object>();

const reportCatalog: ReportSource[] = [
  { provider: "claude-code", accountAlias: "0123456789abcdef", sourceRef: "1".repeat(64) },
  { provider: "codex", accountAlias: initial.accountAlias, sourceRef: "2".repeat(64) },
];
const priorReport: Balance = {
  ...initial, planId: "delivered-plan", cycleStartMs: Date.UTC(2020, 0, 1), cycleEndMs: Date.UTC(2099, 0, 1),
  observedAtMs: Date.UTC(2021, 0, 1), issuedAtMs: Date.UTC(2021, 0, 2), cycleRef: "a".repeat(64),
};
const reports = new WeakMap<object, ReportReview>();
const recorded = new WeakMap<object, Balance>();

function reportFixture(operation: Record<string, unknown>, state: object) {
  if (new URLSearchParams(window.location.search).get("reportInbox") !== "1") throw new Error();
  if (operation.type === "sources") return { status: "sources", items: structuredClone(reportCatalog) };
  const source = reportCatalog.find((item) => item.sourceRef === operation.sourceRef);
  if (!source) throw new Error();
  if (operation.type === "review") {
    reports.delete(state);
    pending.delete(state);
    if (source.provider === "claude-code") return { status: "waiting", source };
    if (recorded.has(state) || saved.has(state)) throw new Error();
    const balance = {
      ...priorReport, revision: "2", usedNano: updated.usedNano, remainingNano: updated.remainingNano,
      observedAtMs: Date.UTC(2021, 0, 3), issuedAtMs: Date.UTC(2021, 0, 4),
    };
    const ticket: ReportReview = {
      status: "review", review: crypto.randomUUID(), source, expiresAtMs: Date.now() + 120000,
      summary: { balance, previous: priorReport, replay: false, detail },
    };
    reports.set(state, ticket);
    return structuredClone(ticket);
  }
  const ticket = reports.get(state);
  if (operation.type !== "apply" || !ticket || ticket.review !== operation.review) throw new Error();
  reports.delete(state);
  if (source !== ticket.source || operation.confirmed !== true || ticket.expiresAtMs <= Date.now()) throw new Error();
  recorded.set(state, ticket.summary.balance);
  return structuredClone({ status: "applied", review: ticket.review, source, summary: ticket.summary, recorded: ticket.summary.balance });
}

function previous(n: number): Balance {
  return {
    ...initial, cycleRef: n.toString(16).padStart(64, "0"), planId: "previous-example",
    cycleStartMs: initial.cycleStartMs - n * 2592000000,
    cycleEndMs: initial.cycleStartMs - (n - 1) * 2592000000,
    observedAtMs: initial.cycleStartMs - n * 2592000000 + 30000,
    issuedAtMs: initial.cycleStartMs - n * 2592000000 + 60000,
  };
}

type Comparison = {
  cycleRef: string; revision: string; limit: number; turns: number; checked: number; ticket: string; expiresAtMs: number;
};

const comparisons = new WeakMap<object, Comparison>();
const changedOnce = new WeakSet<object>();

function comparisonFixture(state: object, current: Balance, operation: Record<string, unknown>) {
  const fixture = new URLSearchParams(window.location.search).get("reportCompare");
  if (fixture !== "bulk" && fixture !== "limit") throw new Error();
  let scan = comparisons.get(state);
  const rows = [current, ...Array.from({ length: 11 }, (_, i) => previous(i + 1))];
  if (operation.type === "begin") {
    comparisons.delete(state);
    const report = rows.find((row) => row.cycleRef === operation.cycleRef && row.revision === operation.revision);
    if (!report) throw new Error();
    const target = { cycleRef: report.cycleRef, revision: report.revision, limit: 1024 };
    if (report === current && fixture === "limit") return { ...target, status: "limit", turns: 1025 };
    const short = new URLSearchParams(window.location.search).get("comparisonWindow") === "short";
    scan = { ...target, turns: report === current ? 257 : 0, checked: 0,
      ticket: crypto.randomUUID(), expiresAtMs: Date.now() + (short ? 5000 : 300000) };
    comparisons.set(state, scan);
  } else {
    if (!scan || operation.ticket !== scan.ticket) throw new Error();
    if (operation.type === "cancel") {
      comparisons.delete(state);
      return { status: "cancelled", ticket: scan.ticket };
    }
    if (operation.type !== "advance" || operation.checked !== scan.checked || scan.expiresAtMs <= Date.now()) throw new Error();
    if (scan.checked === 16 && !changedOnce.has(state)
      && new URLSearchParams(window.location.search).get("comparisonChanged") === "1") {
      changedOnce.add(state);
      comparisons.delete(state);
      throw new Error("Comparison changed");
    }
    scan.checked = Math.min(scan.turns, scan.checked + 16);
  }
  if (scan.checked < scan.turns) return { ...scan, status: "scanning" };
  comparisons.delete(state);
  const { cycleRef, revision } = scan;
  const report = rows.find((row) => row.cycleRef === cycleRef && row.revision === revision);
  if (!report) throw new Error();
  return { ...scan, status: "compared", balance: structuredClone(report), detail: {
    status: "verified", turns: scan.turns, held: scan.turns ? 13 : 0, newer: scan.turns ? 5 : 0,
    coveredNano: scan.turns ? "2570000000" : "0", aboveReported: scan.turns > 0,
  } };
}

export function balanceFixture(args: Record<string, unknown>, state: { generation: string }) {
  const { generation, action } = args.request as { generation: string; action: Record<string, unknown> };
  if (action.type === "restrictedRenewal" && generation === state.generation) {
    return { generation, result: restrictedExample(action.operation as Record<string, unknown>) };
  }
  if (action.type === "independentLimit" && generation === state.generation) {
    return { generation, result: personalLimitFixture(action.operation as Record<string, unknown>) };
  }
  if (action.type === "independentPeriods" && generation === state.generation) {
    return { generation, result: independentExample(action.operation as Record<string, unknown>) };
  }
  if (action.type === "periodWindows" && generation === state.generation) {
    return { generation, result: periodWindowExample(action.operation as Record<string, unknown>) };
  }
  if (action.type === "periodScan" && generation === state.generation) {
    return { generation, result: periodExample(action.operation as Record<string, unknown>) };
  }
  if ((action.type === "boundary" || action.type === "triggerBoundary") && generation === state.generation) return { generation, result: cycleExample(action) };
  if (new URLSearchParams(window.location.search).get("fleetFixture") !== "subscription-balance"
    || generation !== state.generation) throw new Error("No subscription example");
  const delivered = new URLSearchParams(window.location.search).get("reportInbox") === "1";
  const current = delivered ? recorded.get(state) ?? priorReport : saved.has(state) ? updated : initial;
  const respond = (result: object) => ({ generation, result });
  if (action.type === "comparisonScan") return respond(comparisonFixture(state, current, action.operation as Record<string, unknown>));
  if (action.type === "inbox") return respond(reportFixture(action.operation as Record<string, unknown>, state));
  if (action.type === "history") {
    if (action.cursor) return respond({ status: "history", items: [previous(11)], unverified: 0, cursor: null });
    return respond({ status: "history", items: [current, ...Array.from({ length: 10 }, (_, n) => previous(n + 1))],
      unverified: 1, cursor: { watermark: "13", before: "2" } });
  }
  if (action.type === "compare") {
    const row = [current, ...Array.from({ length: 11 }, (_, n) => previous(n + 1))]
      .find((item) => item.cycleRef === action.cycleRef && item.revision === action.revision);
    if (!row) throw new Error();
    return respond({ status: "compared", balance: row, detail: row === current ? detail : { status: "unverified" } });
  }
  const ticket = pending.get(state);
  if (action.type === "dismiss" && reports.has(state) && reports.get(state)?.review === action.review) {
    reports.delete(state);
    return respond({ status: "dismissed", review: action.review });
  }
  if (action.type === "dismiss" && ticket?.review === action.review) {
    pending.delete(state);
    return respond({ status: "dismissed", review: action.review });
  }
  const envelope = JSON.parse(String(action.statement));
  if (envelope.signatureHex !== "0".repeat(128) || JSON.parse(envelope.payload).reportId !== "example-report") throw new Error();
  if (action.type === "review") {
    reports.delete(state);
    const next: Review = { status: "review", review: crypto.randomUUID(), expiresAtMs: Date.now() + 120000,
      summary: { balance: updated, previous: current, replay: current === updated, detail } };
    pending.set(state, next);
    return respond(next);
  }
  if (action.type === "apply" && action.confirmed && ticket && ticket.review === action.review && ticket.expiresAtMs > Date.now()) {
    saved.add(state);
    pending.delete(state);
    return respond({ status: "applied", review: ticket.review, summary: ticket.summary });
  }
  throw new Error();
}
