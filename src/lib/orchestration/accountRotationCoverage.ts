// A generation is a signed, server-bound identity. Never derive one
// from account names, from the order of runs or from the current slot.
import { validNano } from "./nanoUsd";
import { fields } from "./workerOperation";
import type { BillingWindow } from "./periodWindows";
import type { CycleReview } from "./sharedCycleCoverage";

export type FundedLogin = {
  credentialGeneration: string;
  scheduledAtMs: number | null;
  approvedStartMs?: number;
  activatedAtMs: number | null;
  expiresAtMs: number;
  firstUseMs: number;
  lastEvidenceMs: number;
  active: boolean;
  dispatches: number;
  turns: number;
  reports: number;
  netNano: string;
  coveredNano: string;
  review: string;
};

type Report = { startMs: number; observedAtMs: number; issuedAtMs: number };
const time = (value: number | null): value is number =>
  value !== null && Number.isSafeInteger(value) && value >= 0 && value <= 8.64e15;
const within = (count: number, upper: number) => Number.isSafeInteger(count) && count > 0 && count <= upper;

function transition(row: FundedLogin, previous: FundedLogin | undefined) {
  const deferred = Object.hasOwn(row, "approvedStartMs");
  if (!previous) return !deferred && row.scheduledAtMs === null && row.activatedAtMs === null;
  if (deferred && row.approvedStartMs !== previous.expiresAtMs) return false;
  return time(row.scheduledAtMs) && time(row.activatedAtMs)
    && row.scheduledAtMs >= (previous.activatedAtMs ?? 0)
    && row.scheduledAtMs < previous.expiresAtMs && row.activatedAtMs >= previous.expiresAtMs
    && row.firstUseMs >= row.activatedAtMs && row.expiresAtMs > previous.expiresAtMs
    && BigInt(row.credentialGeneration) > BigInt(previous.credentialGeneration);
}

export function completeRotationCoverage(logins: FundedLogin[] | undefined, reports: Report[], windows: BillingWindow[],
  reset: number, until: number, used: Set<string>, cycles?: CycleReview[]): boolean {
  if (!Array.isArray(logins) || logins.length < 2 || logins.length > 8) return false;
  // sharedCoverage has already reconciled each portion against one window.
  // Reconcile the very same portions, in order, against each login as well.
  const portions = cycles?.flatMap((period) => period.portions);
  const count = portions?.length ?? reports.length;
  let offset = 0;
  let billed = 0;
  let previous: FundedLogin | undefined;
  for (const row of logins) {
    if (!row || !fields(row, Object.hasOwn(row, "approvedStartMs") ? 14 : 13)
      || !validNano(row.credentialGeneration) || row.credentialGeneration === "0"
      || BigInt(row.credentialGeneration) > 9223372036854775807n
      || typeof row.review !== "string" || !/^[a-f0-9]{64}$/.test(row.review) || used.has(row.review)
      || !time(row.firstUseMs) || row.firstUseMs >= reset || !time(row.lastEvidenceMs)
      || row.lastEvidenceMs < row.firstUseMs || row.lastEvidenceMs > Date.now()
      || !time(row.expiresAtMs) || row.lastEvidenceMs >= row.expiresAtMs
      || row.active !== (row === logins.at(-1)) || (row.active ? row.expiresAtMs < until : row.expiresAtMs > Date.now())
      || !transition(row, previous) || !within(row.turns, 1024) || !within(row.dispatches, row.turns)
      || !within(row.reports, count - offset) || !validNano(row.netNano) || !validNano(row.coveredNano)) return false;
    const owned = portions?.slice(offset, offset + row.reports);
    if (owned?.some((p) => p.credentialGeneration !== row.credentialGeneration)) return false;
    const periods = owned ?? reports.slice(offset, offset + row.reports);
    if (periods.some((p) => p.observedAtMs < row.firstUseMs || p.issuedAtMs > row.lastEvidenceMs)) return false;
    const charges = owned
      ? owned.map((p) => ({ turns: p.turns, netNano: p.netNano, throughReportNano: p.coveredNano }))
      : windows.filter((window) => reports.slice(offset, offset + row.reports).some((p) => p.startMs === window.startMs));
    if (charges.reduce((n, w) => n + w.turns, 0) !== row.turns
      || charges.reduce((n, w) => n + BigInt(w.netNano), 0n) !== BigInt(row.netNano)
      || charges.reduce((n, w) => n + BigInt(w.throughReportNano), 0n) !== BigInt(row.coveredNano)) return false;
    used.add(row.review);
    offset += row.reports;
    billed += charges.length;
    previous = row;
  }
  return offset === count && billed === (portions?.length ?? windows.length);
}
