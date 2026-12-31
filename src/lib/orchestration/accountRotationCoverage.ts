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
  seriesApproval?: { approvedAtMs: number; position: number; total: number };
  activatedAtMs: number | null;
  expiresAtMs: number;
  active: boolean;
  dispatches: number;
  turns: number;
  reports: number;
  review: string;
} & (
  | { localIdle?: never; otherClaims?: never; firstUseMs: number; lastEvidenceMs: number; netNano: string; coveredNano: string }
  | { localIdle: true; otherClaims: number; firstUseMs: null; lastEvidenceMs: null; netNano: null; coveredNano: null }
);

type Report = { startMs: number; observedAtMs: number; issuedAtMs: number };
const time = (value: number | null): value is number =>
  value !== null && Number.isSafeInteger(value) && value >= 0 && value <= 8.64e15;
const within = (count: number, upper: number) => Number.isSafeInteger(count) && count > 0 && count <= upper;

function seriesFollows(row: FundedLogin, previous: FundedLogin | undefined) {
  const prior = previous?.seriesApproval;
  const continuing = !!prior && prior.position < prior.total;
  if (!Object.hasOwn(row, "seriesApproval")) return !continuing;
  const series = row.seriesApproval;
  if (!previous || !series || !fields(series, 3) || !Object.hasOwn(row, "approvedStartMs")
    || !time(row.scheduledAtMs) || !time(series.approvedAtMs) || series.approvedAtMs > row.scheduledAtMs
    || !within(series.total, 7) || series.total < 2 || !within(series.position, series.total)) return false;
  if (series.position === 1) return !continuing && series.approvedAtMs === row.scheduledAtMs;
  // A local period may begin after an earlier switch in the same sequence.
  if (previous.activatedAtMs === null) return !prior && series.approvedAtMs < row.scheduledAtMs;
  return continuing && series.position === prior.position + 1 && series.total === prior.total
    && series.approvedAtMs === prior.approvedAtMs && row.scheduledAtMs === previous.activatedAtMs;
}

function transition(row: FundedLogin, previous: FundedLogin | undefined) {
  if (!seriesFollows(row, previous)) return false;
  const deferred = Object.hasOwn(row, "approvedStartMs");
  if (!previous) return !deferred && row.scheduledAtMs === null && row.activatedAtMs === null;
  if (deferred && row.approvedStartMs !== previous.expiresAtMs) return false;
  return time(row.scheduledAtMs) && time(row.activatedAtMs)
    && row.scheduledAtMs >= (previous.activatedAtMs ?? 0)
    && row.scheduledAtMs < previous.expiresAtMs && row.activatedAtMs >= previous.expiresAtMs
    && row.activatedAtMs < row.expiresAtMs && (row.localIdle || row.firstUseMs >= row.activatedAtMs)
    && BigInt(row.credentialGeneration) > BigInt(previous.credentialGeneration);
}

export function completeRotationCoverage(logins: FundedLogin[] | undefined, reports: Report[], windows: BillingWindow[],
  reset: number, until: number, used: Set<string>, cycles?: CycleReview[], includeIdle = false): boolean {
  if (!Array.isArray(logins) || logins.length < 2 || logins.length > 8) return false;
  // sharedCoverage has already reconciled each portion against one window.
  // Reconcile the very same portions, in order, against each login as well.
  const portions = cycles?.flatMap((period) => period.portions);
  const count = portions?.length ?? reports.length;
  let offset = 0;
  let billed = 0;
  let idle = 0;
  let previous: FundedLogin | undefined;
  for (const row of logins) {
    if (!row || !fields(row, 13 + (row.localIdle === true ? 2 : 0) + Number(Object.hasOwn(row, "approvedStartMs")) + Number(Object.hasOwn(row, "seriesApproval")))
      || !validNano(row.credentialGeneration) || row.credentialGeneration === "0"
      || BigInt(row.credentialGeneration) > 9223372036854775807n
      || typeof row.review !== "string" || !/^[a-f0-9]{64}$/.test(row.review) || used.has(row.review)
      || !time(row.expiresAtMs)
      || row.active !== (row === logins.at(-1)) || (row.active ? row.expiresAtMs < until : row.expiresAtMs > Date.now())
      || !transition(row, previous)) return false;
    if (row.localIdle === true) {
      // A retired interval is never a charge or a report. Both paid
      // endpoints and the following position in this series must exist.
      if (!includeIdle || !previous || row.active || !row.seriesApproval
        || !Number.isSafeInteger(row.otherClaims) || row.otherClaims < 0 || row.otherClaims > 1024
        || row.seriesApproval.position >= row.seriesApproval.total
        || row.firstUseMs !== null || row.lastEvidenceMs !== null || row.netNano !== null || row.coveredNano !== null
        || row.dispatches !== 0 || row.turns !== 0 || row.reports !== 0) return false;
      idle++;
      used.add(row.review);
      previous = row;
      continue;
    }
    if (Object.hasOwn(row, "localIdle") || !time(row.firstUseMs) || row.firstUseMs >= reset || !time(row.lastEvidenceMs)
      || row.lastEvidenceMs < row.firstUseMs || row.lastEvidenceMs > Date.now() || row.lastEvidenceMs >= row.expiresAtMs
      || !within(row.turns, 1024) || !within(row.dispatches, row.turns)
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
  return includeIdle === (idle > 0) && offset === count && billed === (portions?.length ?? windows.length);
}
