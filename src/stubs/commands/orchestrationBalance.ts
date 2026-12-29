// Browser-only sample data. The all-zero example signature cannot authorize
// an import through the native command. No credentials or file reads.
import { cycleExample } from "./orchestrationBudget";
import type { Balance, Detail, Review } from "../../lib/orchestration/subscriptionBalance";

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

function previous(n: number): Balance {
  return {
    ...initial, cycleRef: n.toString(16).padStart(64, "0"), planId: "previous-example",
    cycleStartMs: initial.cycleStartMs - n * 2592000000,
    cycleEndMs: initial.cycleStartMs - (n - 1) * 2592000000,
    observedAtMs: initial.cycleStartMs - n * 2592000000 + 30000,
    issuedAtMs: initial.cycleStartMs - n * 2592000000 + 60000,
  };
}

export function balanceFixture(args: Record<string, unknown>, state: { generation: string }) {
  const { generation, action } = args.request as { generation: string; action: Record<string, unknown> };
  if ((action.type === "boundary" || action.type === "triggerBoundary") && generation === state.generation) return { generation, result: cycleExample(action) };
  if (new URLSearchParams(window.location.search).get("fleetFixture") !== "subscription-balance"
    || generation !== state.generation) throw new Error("No subscription example");
  const current = saved.has(state) ? updated : initial;
  const respond = (result: object) => ({ generation, result });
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
  if (action.type === "dismiss" && ticket?.review === action.review) {
    pending.delete(state);
    return respond({ status: "dismissed", review: action.review });
  }
  const envelope = JSON.parse(String(action.statement));
  if (envelope.signatureHex !== "0".repeat(128) || JSON.parse(envelope.payload).reportId !== "example-report") throw new Error();
  if (action.type === "review") {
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
