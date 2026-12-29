// Cumulative issuer checkpoints are observations of one grant. Only the
// per-login increments may be added, never the cumulative observations.
import { validNano } from "./nanoUsd";
import { fields } from "./workerOperation";
import type { BillingWindow } from "./periodWindows";

type Portion = {
  credentialGeneration: string;
  firstRevision: string;
  revision: string;
  observedAtMs: number;
  issuedAtMs: number;
  turns: number;
  netNano: string;
  coveredNano: string;
  usedNano: string;
  remainingNano: string;
};

export type CycleReview = {
  startMs: number;
  endMs: number;
  portions: Portion[];
  review: string;
};

type Report = Pick<BillingWindow, "startMs" | "endMs" | "revision" | "observedAtMs"
  | "usedNano" | "grantedNano" | "remainingNano"> & { issuedAtMs: number };

const generation = (id: string) => validNano(id) && id !== "0" && BigInt(id) <= 9223372036854775807n;
const version = (n: string) => validNano(n) && n !== "0" && BigInt(n) <= 64n;

export function sharedCoverage(rows: CycleReview[] | undefined, reports: Report[], windows: BillingWindow[], used: Set<string>) {
  if (!Array.isArray(rows) || rows.length !== reports.length || !rows.length || rows.length > 32) return;
  let sharedCycles = 0;
  let revisions = 0;
  let prior = 0n;
  let matched = 0;
  for (const [index, row] of rows.entries()) {
    const report = reports[index];
    if (!fields(row, 4) || !version(report.revision)
      || typeof row.review !== "string" || !/^[0-9a-f]{64}$/.test(row.review) || used.has(row.review)
      || row.startMs !== report.startMs || row.endMs !== report.endMs
      || !Array.isArray(row.portions) || !row.portions.length || row.portions.length > 8) return;
    used.add(row.review);
    revisions += Number(report.revision);
    if (revisions > 64) return;
    const billed = windows.find((window) => window.startMs === report.startMs);
    if (billed) {
      if (billed.comparison !== "equal") return;
      matched++;
    } else if (row.portions.length !== 1 || report.usedNano !== "0") return;
    if (row.portions.length > 1) sharedCycles++;
    let turns = 0;
    let net = 0n;
    let credit = 0n;
    let previous: Portion | undefined;
    for (const point of row.portions) {
      if (!fields(point, 10) || !generation(point.credentialGeneration) || BigInt(point.credentialGeneration) < prior
        || !version(point.firstRevision) || !version(point.revision)
        || Number(point.firstRevision) !== Number(previous?.revision ?? 0) + 1
        || Number(point.revision) < Number(point.firstRevision)
        || !Number.isSafeInteger(point.observedAtMs) || !Number.isSafeInteger(point.issuedAtMs)
        || point.observedAtMs < report.startMs || point.observedAtMs > Math.min(report.endMs, point.issuedAtMs)
        || point.issuedAtMs > report.issuedAtMs
        || (previous && (point.credentialGeneration === previous.credentialGeneration
          || point.observedAtMs <= previous.issuedAtMs))
        || !Number.isSafeInteger(point.turns) || (billed ? point.turns < 1 || point.turns > billed.turns : point.turns !== 0)
        || ![point.netNano, point.coveredNano, point.usedNano, point.remainingNano].every(validNano)) return;
      if (billed && point.netNano === "0" && point.coveredNano === "0") return;
      turns += point.turns;
      net += BigInt(point.netNano);
      credit += BigInt(point.coveredNano);
      if (credit !== BigInt(point.usedNano) || credit + BigInt(point.remainingNano) !== BigInt(report.grantedNano)) return;
      prior = BigInt(point.credentialGeneration);
      previous = point;
    }
    if (!previous || previous.revision !== report.revision || previous.observedAtMs !== report.observedAtMs
      || previous.issuedAtMs !== report.issuedAtMs || previous.usedNano !== report.usedNano
      || previous.remainingNano !== report.remainingNano || turns !== (billed?.turns ?? 0)
      || net !== BigInt(billed?.netNano ?? "0") || credit !== BigInt(billed?.throughReportNano ?? "0")) return;
  }
  if (sharedCycles > 0 && matched === windows.length) return { sharedCycles, revisions };
}
