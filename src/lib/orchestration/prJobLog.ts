import { orchestrationRequest } from "./ipc";
import { type ModelRoute, validModelRoute } from "./modelReview";
import type { JobSource, PrCheck, PrPage, PrTarget } from "./prChecks";
import type { PrReview } from "./prRefresh";
import { fields, time, uuid } from "./workerOperation";

export const tailBytes = 128 * 1024;
interface Bound {
  ticket: string;
  check: string;
  job: JobSource;
  head: string;
  review: string;
  target: PrTarget;
  expiresAtMs: number;
}
export interface LogReview extends Bound {
  status: "logReview";
  authenticated: boolean;
  route: ModelRoute;
  maxBytes: number;
}
export interface LogProgress {
  status: "progress";
  target: PrTarget;
  review: string;
  ticket: string;
  phase: "connecting" | "receiving" | "verifying";
  received: number;
  total: number | null;
}
interface Diagnostic { level: "error" | "warning"; text: string; fromEnd: number }
export interface Excerpt {
  received: number;
  sourceBytes: string;
  partial: boolean;
  rows: Diagnostic[];
  omitted: number;
  withheld: number;
}
export interface LogReply extends Bound { status: "log"; tail: Excerpt }

type Response = LogReview | LogReply | LogProgress | { status: "dismissed"; review: string; target: PrTarget; ticket: string };
type Command = { type: "review"; check: string } | { type: "progress" | "dismiss"; review: string }
  | { type: "read"; review: string; confirmed: true };

const sameTarget = (a: PrTarget, b: PrTarget) => fields(a, 5) && a.taskId === b.taskId && a.runId === b.runId
  && a.generation === b.generation && a.prNumber === b.prNumber && a.repoId === b.repoId;
const literal = (id: string) => typeof id === "string" && /^[1-9]\d{0,19}$/.test(id) && BigInt(id) <= 18446744073709551615n;
const sameJob = (a: JobSource, b: JobSource) => fields(a, 2) && literal(a.jobId) && literal(a.runId)
  && a.jobId === b.jobId && a.runId === b.runId;

async function send(view: PrReview, command: Command) {
  const requestId = "pr-actions-" + crypto.randomUUID();
  const reply = await orchestrationRequest<Response>("pr.watch", {
    mode: "manual", target: view.target, operation: { type: "log", ticket: view.ticket, command },
  }, requestId);
  const result = reply?.result;
  if (!fields(reply, 4) || reply.ok !== true || reply.requestId !== requestId || !result || !sameTarget(result.target, view.target)
    || result.ticket !== view.ticket || !uuid(result.review) || ("review" in command && result.review !== command.review)
    || (reply.seq !== "0" && (!reply.seq || !literal(reply.seq)))) throw new Error();
  return result;
}

export async function reviewJob(view: PrReview, page: PrPage, row: PrCheck, route: ModelRoute) {
  const report = page.report;
  if (!report || report.ticket !== view.ticket || report.expiresAtMs <= Date.now() || !sameTarget(view.target, page)
    || view.head !== page.head || !row.job || !report.checks.slice(report.offset).includes(row)
    || !["failure", "timedOut", "startupFailure"].includes(row.state)) throw new Error();
  const result = await send(view, { type: "review", check: row.id });
  if (result.status !== "logReview" || !fields(result, 11) || result.check !== row.id || !sameJob(result.job, row.job)
    || result.head !== view.head || result.authenticated !== view.authenticated || result.maxBytes !== tailBytes
    || !validModelRoute(result.route) || result.route.mode !== route.mode
    || !fields(result.route, route.mode === "custom" ? 2 : 1)
    || (route.mode === "custom" && (result.route.mode !== "custom" || result.route.url !== route.url))
    || !time(result.expiresAtMs) || result.expiresAtMs > report.expiresAtMs
    || result.expiresAtMs <= Date.now() || result.expiresAtMs > Date.now() + 60_000) throw new Error();
  return result;
}

export async function dismissJob(view: PrReview, proof: LogReview) {
  const result = await send(view, { type: "dismiss", review: proof.review });
  if (result.status !== "dismissed" || !fields(result, 4)) throw new Error();
}

const bounded = (n: number) => Number.isSafeInteger(n) && n >= 0 && n <= tailBytes;
const rank = { connecting: 0, receiving: 1, verifying: 2 };

export async function jobProgress(view: PrReview, proof: LogReview, before?: LogProgress) {
  const result = await send(view, { type: "progress", review: proof.review });
  if (result.status !== "progress" || !fields(result, 7) || !bounded(result.received)
    || !Object.prototype.hasOwnProperty.call(rank, result.phase)
    || (result.phase === "connecting" ? result.received !== 0 || result.total !== null
      : result.total === null || !bounded(result.total) || !result.total || result.received > result.total)
    || (result.phase === "verifying" && result.received !== result.total)
    || (before && (before.review !== proof.review || rank[before.phase] > rank[result.phase]
      || before.received > result.received || (before.total !== null && before.total !== result.total)))) throw new Error();
  return result;
}

function visible(text: string) {
  return typeof text === "string" && !!text && text.trim() === text && new TextEncoder().encode(text).length <= 240
    && !/[\p{Cc}\p{Cs}<>@[\]\\/:=%?&#$*|`\u061c\u200b-\u200f\u2028-\u202e\u2060-\u206f\ufeff]/u.test(text)
    && !/www\.|gh[psuor]_|github_pat_|private key|access token|set-cookie|bearer |basic |sk-ant-|sk-proj-|xoxb-|lease-|-----/i.test(text)
    && text.split(/[^a-zA-Z0-9_.+-]/).every((v) => v.length <= 32 && v.replace(/\D/g, "").length < 12);
}

export function parseJobLog(result: LogReply, page: PrPage, proof: LogReview, now = Date.now()) {
  const tail = result?.tail;
  if (!fields(result, 9) || result.status !== "log" || result.ticket !== proof.ticket || result.review !== proof.review
    || !sameTarget(result.target, page) || result.check !== proof.check || !sameJob(result.job, proof.job)
    || page.report?.ticket !== result.ticket || result.head !== page.head || result.head !== proof.head
    || result.expiresAtMs !== page.report.expiresAtMs || result.expiresAtMs <= now
    || !fields(tail, 6) || !bounded(tail.received) || !tail.received || !literal(tail.sourceBytes)
    || !bounded(tail.omitted) || !bounded(tail.withheld) || !Array.isArray(tail.rows) || tail.rows.length > 8
    || tail.rows.length + tail.omitted + tail.withheld > tail.received || (tail.omitted && tail.rows.length !== 8)
    || (BigInt(tail.sourceBytes) > BigInt(tailBytes)
      ? tail.partial !== true || tail.received !== tailBytes
      : tail.partial !== false || String(tail.received) !== tail.sourceBytes)) throw new Error();
  let prior = 0;
  let used = 0;
  for (const row of tail.rows) {
    if (!fields(row, 3) || !["error", "warning"].includes(row.level) || !visible(row.text)
      || !bounded(row.fromEnd) || row.fromEnd <= prior || row.fromEnd > tail.received) throw new Error();
    used += new TextEncoder().encode(row.text).length;
    prior = row.fromEnd;
  }
  if (used > tail.received) throw new Error();
  return tail;
}

export async function readJob(view: PrReview, page: PrPage, proof: LogReview) {
  if (Date.now() >= proof.expiresAtMs || proof.ticket !== view.ticket || page.report?.ticket !== view.ticket) throw new Error();
  const result = await send(view, { type: "read", review: proof.review, confirmed: true });
  if (result.status !== "log") throw new Error();
  return parseJobLog(result, page, proof);
}
