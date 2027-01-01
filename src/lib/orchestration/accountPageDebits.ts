import { validNano } from "./nanoUsd";
import type { AccountTurn } from "./providerAccountEvidence";

export type TurnGroup = "statement" | "local" | "pending" | "mixed" | "released";
export type TurnFilter = TurnGroup | "all" | "unlogged" | "previous" | "compared" | "variance";

type Origin = Pick<AccountTurn, "instanceAlias" | "credentialGeneration"> & {
  id: string;
  items: AccountTurn[];
};

function sameOrigin(turn: AccountTurn, origin: Origin) {
  return turn.instanceAlias === origin.instanceAlias && turn.credentialGeneration === origin.credentialGeneration;
}

function turnGroup(turn: AccountTurn): TurnGroup {
  switch (turn.status) {
    case "settled": return turn.invoice ? "statement" : "local";
    case "reserved":
    case "unknown": return "pending";
    case "mixed": return "mixed";
    case "released": return "released";
  }
}

// Consume one validated page, with exactly one row per original turn. The
// reader already checks all response counts, service tiers and price windows.
// Never add windows, scopes, original currencies or holds to a debit.
export function pageDebits(items: readonly AccountTurn[]) {
  const counts: Record<TurnFilter, number> = {
    all: items.length, statement: 0, local: 0, pending: 0, mixed: 0, released: 0, unlogged: 0, previous: 0,
    compared: 0, variance: 0,
  };
  const totals = { statement: 0n, local: 0n };
  const estimates = { requests: 0, reference: 0n };
  const matched = { requests: 0, reference: 0n, debit: 0n, above: 0, below: 0 };
  const origins: Origin[] = [];
  const rows = items.map((turn, index) => ({
    turn, index, group: turnGroup(turn), unlogged: !!turn.gatewayUsage?.responsesEstimate,
    compared: false, variance: false,
  }));

  for (const row of rows) {
    const { turn, group } = row;
    counts[group]++;
    if (!turn.sameCredential) counts.previous++;
    // A verified account page can include several instances using the
    // same generation. Keep the ordinal local to these eight rows.
    const origin = origins.find((entry) => sameOrigin(turn, entry));
    if (origin) origin.items.push(turn);
    else origins.push({
      id: String(origins.length + 1), instanceAlias: turn.instanceAlias,
      credentialGeneration: turn.credentialGeneration, items: [turn],
    });

    const usage = turn.gatewayUsage;
    const price = usage?.responsesComparison;
    if (usage?.responsesEstimate) {
      const { referenceNanoUsd } = usage.responsesEstimate;
      if (group !== "pending" || turn.invoice || price || turn.records || turn.unassignedOnDispatch
        || !validNano(referenceNanoUsd)) return;
      counts.unlogged++;
      estimates.requests += usage.requests;
      estimates.reference += BigInt(referenceNanoUsd);
    }

    if (group !== "local" && group !== "statement") continue;
    // A missing debit must never turn into an implicit zero.
    if (!validNano(turn.settledNano) || (turn.invoice && turn.invoice.budgetNano !== turn.settledNano)) return;
    const debit = BigInt(turn.settledNano);
    totals[group] += debit;

    // Extra or unassigned records break whole-turn coverage. Both sides of
    // the comparison and its filters must use the exact same signed turns.
    if (group !== "statement" || !usage || price?.referenceNanoUsd === undefined
      || price.agree !== usage.requests || turn.records !== price.agree || turn.unassignedOnDispatch) continue;
    if (!validNano(price.referenceNanoUsd)) return;
    const reference = BigInt(price.referenceNanoUsd);
    row.compared = true;
    row.variance = debit !== reference;
    counts.compared++;
    matched.requests += usage.requests;
    matched.reference += reference;
    matched.debit += debit;
    if (debit > reference) matched.above++;
    if (debit < reference) matched.below++;
  }
  counts.variance = matched.above + matched.below;
  return {
    counts,
    origins,
    statement: counts.statement ? totals.statement.toString() : null,
    local: counts.local ? totals.local.toString() : null,
    estimate: counts.unlogged ? { requests: estimates.requests, reference: estimates.reference.toString() } : null,
    comparison: counts.compared ? {
      requests: matched.requests, reference: matched.reference.toString(), debit: matched.debit.toString(),
      above: matched.above, below: matched.below,
    } : null,
    matching(filter: TurnFilter, origin?: Origin) {
      return rows.filter(({ group, turn, unlogged, compared, variance }) =>
        (!origin || sameOrigin(turn, origin)) && (filter === "all" || filter === group
          || (filter === "previous" && !turn.sameCredential) || (filter === "unlogged" && unlogged)
          || (filter === "compared" && compared) || (filter === "variance" && variance)));
    },
  };
}
