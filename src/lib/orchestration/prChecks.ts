import { orchestrationRequest, type OrchestrationResponse } from "./ipc";
import { fields, time, uuid } from "./workerOperation";

export interface PrTarget {
  generation: string;
  runId: string;
  taskId: string;
  repoId: string;
  prNumber: number;
}

const categories = {
  success: "passed", failure: "attention", waiting: "pending", running: "pending",
  actionRequired: "attention", cancelled: "attention", startupFailure: "attention",
  timedOut: "attention", stale: "attention", neutral: "other", skipped: "other", unknown: "other",
} as const;
type Category = typeof categories[keyof typeof categories];
type Review = "approved" | "changesRequested" | "commented" | "dismissed" | "other" | "previous" | "unlinked";
export type CheckState = keyof typeof categories;
export interface JobSource { runId: string; jobId: string }
export interface PrCheck { id: string; name: string | null; state: CheckState; job?: JobSource }
interface Report {
  ticket: string;
  observedAtMs: number;
  expiresAtMs: number;
  offset: number;
  total: number;
  next: number | null;
  checks: PrCheck[];
  totals: Record<Category, number>;
  reviews: Record<Review, number>;
  issueComments: number;
  inlineComments: number;
  excluded: number;
}

export interface PrPage extends PrTarget {
  status: "waiting" | "paused" | "terminated" | "failed" | "observed";
  head: string;
  failures: number;
  nextPollAtMs: number | null;
  report?: Report;
}
const reviewFields: Review[] = ["approved", "changesRequested", "commented", "dismissed", "other", "previous", "unlinked"];
const groups: Category[] = ["passed", "attention", "pending", "other"];
const count = (v: number) => Number.isSafeInteger(v) && v >= 0 && v <= 1000;
const u64 = (id: string) => typeof id === "string" && /^[1-9]\d{0,19}$/.test(id)
  && BigInt(id) <= 18446744073709551615n;

export function validPr(repo: string, number: string) {
  const parts = repo.split("/");
  return parts.length === 2 && parts.every((part) => /^[\w.-]{1,128}$/.test(part) && part !== "." && part !== "..")
    && /^[1-9]\d{0,9}$/.test(number);
}

function validLabel(name: unknown) {
  return name === null || (typeof name === "string" && name === name.trim() && /^[a-zA-Z0-9][a-zA-Z0-9 ._()-]{0,95}$/.test(name)
    && !/(gh[pusro]_|github_pat_|bearer |sk-)/i.test(name) && name.split(/[ ()]/).every((part) => part.length <= 32));
}

function matches(actual: PrPage, expected: PrTarget) {
  return actual.runId === expected.runId && actual.taskId === expected.taskId && actual.generation === expected.generation
    && actual.repoId === expected.repoId && actual.prNumber === expected.prNumber;
}

function verifyRows(report: Report, prior: PrPage | undefined, manual: boolean) {
  const previous = prior?.report;
  if (!fields(report, 12) || !uuid(report.ticket) || !count(report.total) || !count(report.excluded)
    || report.total + report.excluded > 1000 || !count(report.issueComments) || !count(report.inlineComments)
    || !Array.isArray(report.checks) || report.offset !== (previous?.next ?? 0)
    || !fields(report.totals, groups.length) || !groups.every((key) => count(report.totals[key]))
    || groups.reduce((sum, key) => sum + report.totals[key], 0) !== report.total
    || !fields(report.reviews, reviewFields.length) || !reviewFields.every((key) => count(report.reviews[key]))
    || reviewFields.reduce((sum, key) => sum + report.reviews[key], 0) > 1000) throw new Error();

  const end = Math.min(report.offset + 16, report.total);
  if (end !== report.offset + report.checks.length || report.next !== (end < report.total ? end : null)) throw new Error();
  if (previous && (previous.next === null || report.ticket !== previous.ticket || previous.total !== report.total
    || report.excluded !== previous.excluded || report.issueComments !== previous.issueComments
    || report.inlineComments !== previous.inlineComments || report.observedAtMs !== previous.observedAtMs
    || report.expiresAtMs !== previous.expiresAtMs || groups.some((key) => previous.totals[key] !== report.totals[key])
    || reviewFields.some((key) => previous.reviews[key] !== report.reviews[key]))) throw new Error();

  const checks = [...(previous?.checks ?? []), ...report.checks];
  if (checks.length !== end) throw new Error();
  const sums = { passed: 0, attention: 0, pending: 0, other: 0 };
  let last = 0n;
  for (const row of checks) {
    if (!fields(row, row?.job === undefined ? 3 : 4) || !u64(row.id) || BigInt(row.id) <= last || !validLabel(row.name)
      || typeof row.state !== "string" || !Object.prototype.hasOwnProperty.call(categories, row.state)) throw new Error();
    if (row.job !== undefined && (!manual || !fields(row.job, 2) || !u64(row.job.runId) || !u64(row.job.jobId)
      || !["failure", "timedOut", "startupFailure"].includes(row.state))) throw new Error();
    last = BigInt(row.id);
    sums[categories[row.state]] += 1;
  }
  if (groups.some((key) => sums[key] > report.totals[key])) throw new Error();
  return { ...report, checks };
}

export function parsePrChecks(
  reply: OrchestrationResponse<PrPage>, requestId: string, target: PrTarget, prior?: PrPage, now = Date.now(),
  manual?: { ticket: string; head: string },
): PrPage {
  const view = reply?.result;
  if (!fields(reply, 4) || reply.ok !== true || reply.requestId !== requestId || typeof reply.seq !== "string"
    || (reply.seq !== "0" && !u64(reply.seq)) || !view || !matches(view, target)
    || !fields(view, view.status === "observed" ? 10 : 9)
    || typeof view.head !== "string" || !/^[a-f0-9]{40}$/.test(view.head) || !count(view.failures) || view.failures > 8
    || (view.nextPollAtMs !== null && !time(view.nextPollAtMs))) throw new Error();
  if (view.status !== "observed") {
    if (manual || prior || !["waiting", "failed", "paused", "terminated"].includes(view.status)
      || (view.status === "failed" && !view.failures) || (view.status === "waiting" && view.failures)) throw new Error();
    return view;
  }
  const item = view.report;
  if (view.failures !== 0 || !item || !time(item.observedAtMs) || !time(item.expiresAtMs)
    || item.observedAtMs > now || item.expiresAtMs <= now
    || (manual
      ? (view.nextPollAtMs !== null || manual.ticket !== item.ticket || manual.head !== view.head
        || item.expiresAtMs - item.observedAtMs !== (item.totals?.pending ? 30_000 : 120_000))
      : (!view.nextPollAtMs || item.expiresAtMs !== Math.min(view.nextPollAtMs, item.observedAtMs + 120_000)))
    || (prior && (!matches(prior, target) || !prior.report || prior.head !== view.head))) throw new Error();
  return { ...view, report: verifyRows(item, prior, !!manual) };
}

export async function readPrChecks(target: PrTarget, prior?: PrPage): Promise<PrPage> {
  if (!validPr(target.repoId, String(target.prNumber)) || !target.generation || !target.runId || !target.taskId
    || (prior && (!matches(prior, target) || !prior.report?.next || prior.report.expiresAtMs <= Date.now()))) throw new Error();
  const requestId = "pr-checks-" + crypto.randomUUID();
  const reply = await orchestrationRequest<PrPage>("pr.watch", {
    mode: "checks", ...target,
    ...(prior?.report && { cursor: { ticket: prior.report.ticket, offset: prior.report.next } }),
  }, requestId);
  return parsePrChecks(reply, requestId, target, prior);
}
