import type { BatchSummary } from "../../lib/orchestration/billingBatch";
import { usagePricingFixture } from "./orchestrationUsage";

// A deterministic renderer fixture. Only the Rust ledger authenticates a bill.
const generation = "browser-stub-gen-1";
let count = 0;
const pending = new WeakMap<object, { review: string; text: string; expiresAtMs: number }>();
const shifted = new WeakSet<object>();

function example(): BatchSummary {
  return {
    provider: "codex", accountAlias: "1234567890abcdef", planId: "monthly", currency: "EUR",
    cycleStartMs: 1796083200000, cycleEndMs: 1798761600000,
    items: [
      {
        dispatchId: "dispatch-a", receiptId: "row-a", revision: "2", grossNano: "3000000000", discountNano: "500000000",
        coveredNano: "500000000", totalNano: "2000000000", budgetNano: "2200000000", held: false,
        ceiling: { totalNanoUsd: "2100000000", breached: true }, replay: false,
        prior: { revision: "1", grossNano: "3000000000", discountNano: "500000000", coveredNano: "1500000000",
          totalNano: "1000000000", budgetNano: "1100000000" },
      }, {
        dispatchId: "dispatch-b", receiptId: "row-b", revision: "2", grossNano: "3000000000", discountNano: "500000000",
        coveredNano: "1500000000", totalNano: "1000000000", budgetNano: "1100000000", held: true,
        ceiling: null, replay: false,
        prior: { revision: "1", grossNano: "3000000000", discountNano: "500000000", coveredNano: "500000000",
          totalNano: "2000000000", budgetNano: "2200000000" },
      },
    ],
    totals: {
      totalNano: "3000000000", budgetNano: "3300000000", newNano: "0", addedNano: "1100000000",
      reducedNano: "1100000000", held: 1, breaches: 1,
    },
  };
}

const advanced = new WeakSet<object>();
const delivery = new WeakMap<object, { challenge: string; head: string; issuedAtMs: number; received: boolean; pickup: boolean; picked: boolean }>();
type InboxAction = { type: string; operation?: InboxAction; challenge?: string; allowPickup?: boolean; sourceRef?: string; after?: string; review?: string; confirmed?: boolean };

function inbox(action: InboxAction, state: object) {
  if (new URLSearchParams(window.location.search).get("inbox") !== "1") throw new Error();
  const account = { sourceRef: "a".repeat(64), accountAlias: "1234567890abcdef", provider: "codex" };
  const before = { ...account, sequence: "1", headSha256: "b".repeat(64), issuedAtMs: 1710112345000 };
  const next = { ...account, sequence: "2", headSha256: "c".repeat(64), issuedAtMs: 1710212345000 };
  const current = advanced.has(state) ? next : before;
  if (action.type === "sources") return { generation, status: "sources", items: [current], blocked: 0 };
  if (action.sourceRef !== current.sourceRef || action.after !== current.headSha256) throw new Error();
  if (action.type === "receive" && action.operation) {
    const op = action.operation;
    const slot = delivery.get(state);
    const settings = new URLSearchParams(window.location.search);
    const pickup = settings.get("issuerPickup");
    const enabled = pickup !== null && pickup !== "off";
    if (op.type === "options") return { generation, status: "options", before: current, pickup: enabled };
    const automatic = op.type === "openIssuer" && enabled && op.allowPickup === true;
    if ((op.type === "open" || automatic) && op.confirmed && !slot && !advanced.has(state)) {
      const challenge = "22345678-0000-4000-8000-" + String(++count).padStart(12, "0");
      const issuedAtMs = Date.now();
      delivery.set(state, { challenge, issuedAtMs, head: current.headSha256, received: false, pickup: automatic, picked: false });
      return { generation, status: "listening", challenge, issuedAtMs, expiresAtMs: issuedAtMs + 300000, before: current,
        ...(automatic ? { pickup: { status: "waiting" } } : {}) };
    }
    if (!slot || slot.challenge !== op.challenge || slot.head !== current.headSha256) throw new Error();
    const { challenge, issuedAtMs } = slot;
    if (op.type === "stop") {
      delivery.delete(state);
      if (pending.get(state)?.text === challenge) pending.delete(state);
      return { generation, status: "stopped", challenge };
    }
    const selection = (altered = false) => slot.pickup ? {
      pickup: slot.picked ? { status: "issued", pageSha256: (altered ? "7" : "4").repeat(64) } : { status: "waiting" },
    } : {};
    if (op.type === "status") {
      slot.received = !settings.has("waitDelivery") && (!slot.pickup || (slot.picked && pickup !== "hold"));
      slot.picked = slot.pickup && pickup !== "waiting";
      return { generation, status: slot.received ? "received" : "listening", challenge,
        issuedAtMs, expiresAtMs: issuedAtMs + 300000, before: current, ...selection() };
    }
    if (!slot.received) throw new Error();
    if (op.type === "review") {
      const review = "12345678-0000-4000-8000-" + String(++count).padStart(12, "0");
      const expiresAtMs = Math.min(Date.now() + 120000, issuedAtMs + 300000);
      pending.set(state, { review, text: challenge, expiresAtMs });
      return { status: "review", generation, challenge, review, expiresAtMs, summary: example(), before, next, ...selection() };
    }
    const ticket = pending.get(state);
    if (!ticket || op.type !== "apply" || !op.confirmed || ticket.review !== op.review
      || ticket.text !== challenge || Date.now() >= ticket.expiresAtMs) throw new Error();
    pending.delete(state);
    delivery.delete(state);
    advanced.add(state);
    const summary = example();
    if (settings.has("changedDelivery")) summary.items.reverse();
    return { status: "applied", generation, challenge, review: op.review, summary, before, next, ...selection(pickup === "changed") };
  }
  if (action.type === "review") {
    if (advanced.has(state)) return { generation, status: "waiting", before: current };
    const review = "12345678-0000-4000-8000-" + String(++count).padStart(12, "0");
    const expiresAtMs = Date.now() + 120000;
    pending.set(state, { review, text: current.headSha256, expiresAtMs });
    return { status: "review", generation, review, expiresAtMs, summary: example(), before, next };
  }
  const ticket = pending.get(state);
  if (action.type !== "apply" || !action.confirmed || !ticket || action.review !== ticket.review
    || ticket.expiresAtMs <= Date.now() || ticket.text !== current.headSha256) throw new Error();
  pending.delete(state);
  advanced.add(state);
  const summary = example();
  if (new URLSearchParams(window.location.search).get("changedPage")) summary.items.reverse();
  return { status: "applied", generation, review: ticket.review, summary, before, next };
}

export function billingBatchFixture(args: Record<string, unknown>, state: { generation: string }) {
  const command = args.request as {
    type: string; generation: string; action?: InboxAction; review?: string; statements?: string[]; confirmed?: boolean;
  };
  if (!usagePricingFixture() || command.generation !== generation || state.generation !== generation) {
    throw new Error("Missing billing preview");
  }
  if (command.type === "inbox" && command.action) return inbox(command.action, state);
  if (command.type === "review") {
    const expiresAtMs = Date.now() + 120000;
    const review = "12345678-0000-4000-8000-" + String(++count).padStart(12, "0");
    pending.set(state, { review, text: JSON.stringify(command.statements), expiresAtMs });
    return { generation, review, expiresAtMs, status: "review", summary: example() };
  }
  const stamp = pending.get(state);
  if (!stamp || stamp.review !== command.review || stamp.expiresAtMs <= Date.now()) throw new Error("Stale preview");
  pending.delete(state);
  const { review } = stamp;
  if (command.type === "dismiss") return { generation, review, status: "dismissed" };
  if (command.type !== "apply" || !command.confirmed || JSON.stringify(command.statements) !== stamp.text) {
    throw new Error("Invalid billing review");
  }
  const summary = example();
  if (new URLSearchParams(window.location.search).get("changedBatch") && !shifted.has(state)) {
    shifted.add(state);
    summary.items.reverse();
  }
  return { generation, review, status: "applied", summary };
}
