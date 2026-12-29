import { billingIdentifier } from "./billingTerms";
import { validNano } from "./nanoUsd";
import type { BillingWindow } from "./periodWindows";
import { fields } from "./workerOperation";

export type FundedRun = {
  runId: string;
  state: "active" | "settled";
  turns: number;
  netNano: string;
  coveredNano: string;
  review: string;
};

// The same policy funds all matching local turns. A partial or repeated
// list of runs must never be accepted as a review of that global selector.
export function completeRunCoverage(rows: FundedRun[] | undefined, anchor: string,
  windows: BillingWindow[], turns: number, used: Set<string>): boolean {
  if (!billingIdentifier(anchor) || !Array.isArray(rows) || rows.length < 2 || rows.length > 16) return false;
  let previous = "";
  let count = 0;
  let found = false;
  let net = 0n;
  let covered = 0n;
  for (const row of rows) {
    if (!fields(row, 6) || !billingIdentifier(row.runId) || row.runId <= previous
      || !(row.state === "active" || row.state === "settled")
      || typeof row.review !== "string" || !/^[0-9a-f]{64}$/.test(row.review) || used.has(row.review)
      || !Number.isSafeInteger(row.turns) || row.turns <= 0 || row.turns > turns
      || !validNano(row.netNano) || !validNano(row.coveredNano)) return false;
    used.add(row.review);
    previous = row.runId;
    found ||= row.runId === anchor && row.state === "active";
    count += row.turns;
    net += BigInt(row.netNano);
    covered += BigInt(row.coveredNano);
  }
  return found && count === turns
    && net === windows.reduce((n, item) => n + BigInt(item.netNano), 0n)
    && covered === windows.reduce((n, item) => n + BigInt(item.throughReportNano), 0n);
}
