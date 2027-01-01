import { validNano } from "./nanoUsd";
import type { AccountTurn } from "./providerAccountEvidence";

export type TurnGroup = "statement" | "local" | "pending" | "mixed" | "released";
export type TurnFilter = TurnGroup | "all" | "unlogged" | "previous";

function turnGroup(turn: AccountTurn): TurnGroup {
  switch (turn.status) {
    case "settled": return turn.invoice ? "statement" : "local";
    case "reserved":
    case "unknown": return "pending";
    case "mixed": return "mixed";
    case "released": return "released";
  }
}

// Consume one validated page, with exactly one row per original turn. Do not
// add scope amounts, provider-currency totals, reference prices or holds.
export function pageDebits(items: readonly AccountTurn[]) {
  const counts: Record<TurnFilter, number> = {
    all: items.length, statement: 0, local: 0, pending: 0, mixed: 0, released: 0, unlogged: 0, previous: 0,
  };
  const totals = { statement: 0n, local: 0n };
  let incomplete = false;
  const rows = items.map((turn, index) => {
    const group = turnGroup(turn);
    counts[group]++;
    if (group === "local" || group === "statement") {
      // The IPC reader already validates settlement and any invoice in USD.
      // A missing debit must never turn into an implicit zero.
      if (!validNano(turn.settledNano) || (turn.invoice && turn.invoice.budgetNano !== turn.settledNano)) {
        incomplete = true;
      } else {
        totals[group] += BigInt(turn.settledNano);
      }
    }
    const unlogged = !!turn.gatewayUsage?.responsesEstimate;
    if (unlogged) counts.unlogged++;
    if (!turn.sameCredential) counts.previous++;
    return { turn, index, group, unlogged };
  });
  if (incomplete) return;
  return {
    counts,
    statement: counts.statement ? totals.statement.toString() : null,
    local: counts.local ? totals.local.toString() : null,
    matching(filter: TurnFilter) {
      return rows.filter(({ group, turn, unlogged }) => filter === "all" || filter === group
        || (filter === "previous" && !turn.sameCredential) || (filter === "unlogged" && unlogged));
    },
  };
}
