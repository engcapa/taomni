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

export function billingBatchFixture(args: Record<string, unknown>, state: { generation: string }) {
  const command = args.request as {
    type: string; generation: string; review?: string; statements?: string[]; confirmed?: boolean;
  };
  if (!usagePricingFixture() || command.generation !== generation || state.generation !== generation) {
    throw new Error("Missing billing preview");
  }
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
