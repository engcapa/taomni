import { invoke } from "@tauri-apps/api/core";
import { validModelRoute, type ModelRoute } from "./modelReview";
import { fields, uuid } from "./workerOperation";

export const utcDay = 86400000;
export const utcToday = () => Math.floor(Date.now() / utcDay) * utcDay;
export const utcDate = (ms: number) => new Date(ms).toISOString().slice(0, 10);

export type CostProvider = "openai" | "anthropic";
export interface CostSelection {
  provider: CostProvider;
  project: string;
  startMs: number;
  endMs: number;
}
type Day = { startMs: number; amountNano: string | null; listNano: string | null };
type Summary = {
  days: Day[];
  reportedDays: number;
  refreshedAtMs: number | null;
  amountNano: string | null;
  listNano: string | null;
};

const statuses = ["pending", "reading", "cancelling", "cancelled", "ready", "failed", "expired"] as const;
const failures = ["route", "limited", "timeout", "invalid", "permission", "service", "cancelled"] as const;
export type CostJob = {
  review: string;
  selection: CostSelection;
  route: ModelRoute;
  status: (typeof statuses)[number];
  reason: (typeof failures)[number] | null;
  summary: Summary | null;
  expiresAtMs: number;
  pages: number;
  bytes: number;
  total: number | null;
};
export interface CostView {
  generation: string;
  route: ModelRoute;
  job: CostJob | null;
  previewOnly?: true;
}
export type CostAction =
  | { type: "status" }
  | { type: "review"; selection: CostSelection; route: ModelRoute }
  | { type: "cancel" | "clear"; review: string }
  | { type: "start"; review: string; confirmed: true; key: string }
  | { type: "exercise"; review: string };

export function validCostScope(selection: CostSelection, now = Date.now()) {
  if (!fields(selection, 4) || typeof selection.project !== "string") return false;
  const { provider, project, startMs, endMs } = selection;
  if (provider === "openai" ? !/^proj_[A-Za-z0-9_-]{1,100}$/.test(project)
    : provider !== "anthropic" || !/^wrkspc_[A-Za-z0-9_-]{1,100}$/.test(project) || startMs < 1767225600000) return false;
  return Number.isSafeInteger(startMs) && Number.isSafeInteger(endMs)
    && startMs % utcDay === 0 && endMs % utcDay === 0 && startMs >= now - 365 * utcDay
    && endMs <= now - now % utcDay && startMs < endMs && endMs - startMs <= 31 * utcDay;
}

export const providerKey = (provider: CostProvider, key: string) => provider === "openai"
  ? /^sk-admin-[a-zA-Z0-9_-]{8,498}$/.test(key) : /^sk-ant-admin01-[a-zA-Z0-9_-]{8,498}$/.test(key);
const amount = (raw: unknown): raw is string => typeof raw === "string" && /^(0|-?[1-9]\d{0,37})$/.test(raw);
const validRoute = (route: ModelRoute) => validModelRoute(route) && fields(route, route.mode === "custom" ? 2 : 1);
const sameRoute = (a: ModelRoute, b: ModelRoute) => a.mode === b.mode
  && (a.mode !== "custom" || (b.mode === "custom" && a.url === b.url));
const sameScope = (a: CostSelection, b: CostSelection) => a.provider === b.provider && a.project === b.project
  && a.startMs === b.startMs && a.endMs === b.endMs;

function validTotals(summary: Summary | null, selection: CostSelection) {
  if (!summary || !fields(summary, 5) || !Array.isArray(summary.days)
    || summary.days.length !== (selection.endMs - selection.startMs) / utcDay) return false;
  const updated = summary.refreshedAtMs;
  if (selection.provider === "openai" ? updated !== null
    : !updated || !Number.isSafeInteger(updated) || updated <= 0 || updated > Date.now() + 60000) return false;
  let count = 0;
  let total = 0n, list = 0n;
  let complete = true;
  for (const [index, day] of summary.days.entries()) {
    if (!fields(day, 3) || day.startMs !== selection.startMs + index * utcDay) return false;
    if (day.amountNano === null) {
      if (day.listNano !== null) return false;
      continue;
    }
    if (!amount(day.amountNano) || (day.listNano !== null && !amount(day.listNano))) return false;
    if (selection.provider === "anthropic" && (day.listNano === null || BigInt(day.amountNano) % 10n || BigInt(day.listNano) % 10n)) return false;
    count++;
    total += BigInt(day.amountNano);
    if (day.listNano === null) complete = false;
    else list += BigInt(day.listNano);
  }
  return count === summary.reportedDays && summary.amountNano === (count ? String(total) : null)
    && summary.listNano === (count && complete ? String(list) : null);
}

function validJob(job: CostJob) {
  if (!fields(job, 10) || !statuses.includes(job.status) || !uuid(job.review) || !validRoute(job.route)
    || !Number.isSafeInteger(job.expiresAtMs) || job.expiresAtMs <= 90000 || job.expiresAtMs > Date.now() + 90000
    || !validCostScope(job.selection, job.expiresAtMs - 90000)
    || !Number.isSafeInteger(job.pages) || job.pages < 0 || job.pages > 8
    || !Number.isSafeInteger(job.bytes) || job.bytes < 0 || job.bytes > 1048576
    || (job.total !== null && (!Number.isSafeInteger(job.total) || job.total < job.bytes || job.total < 1 || job.total > 1048576))) return false;
  if (job.status === "failed" ? !job.reason || !failures.includes(job.reason) : job.reason !== null) return false;
  if (job.status === "ready") {
    return job.pages > 0 && job.bytes > 0 && (job.total === null || job.total === job.bytes) && validTotals(job.summary, job.selection);
  }
  if (job.status === "pending" || job.status === "expired") {
    return job.pages === 0 && job.bytes === 0 && job.total === null && job.summary === null;
  }
  return job.summary === null;
}

// Once Core closes a job, only clearing it can change that statement.
// Compare the per-day figures as well as totals: a balanced adjustment
// can move a charge between days without changing the period total.
function sameStatement(old: CostJob, job: CostJob) {
  if (old.status !== job.status || old.reason !== job.reason || old.pages !== job.pages ||
    old.bytes !== job.bytes || old.total !== job.total) return false;
  const a = old.summary, b = job.summary;
  if (!a || !b) return a === b;
  return a.refreshedAtMs === b.refreshedAtMs && a.reportedDays === b.reportedDays &&
    a.amountNano === b.amountNano && a.listNano === b.listNano && a.days.length === b.days.length &&
    a.days.every((day, i) => day.startMs === b.days[i].startMs && day.amountNano === b.days[i].amountNano &&
      day.listNano === b.days[i].listNano);
}

type CheckAction = Exclude<CostAction, { type: "start" }> | { type: "start"; review: string };

export function currentReport(view: CostView, generation: string, action: CheckAction, previous?: CostView) {
  if (!view || (view.previewOnly !== undefined && view.previewOnly !== true)
    || !fields(view, view.previewOnly ? 4 : 3) || view.generation !== generation || !validRoute(view.route)
    || (previous && (previous.previewOnly !== view.previewOnly || previous.generation !== generation))) return false;
  const job = view.job;
  if (job !== null && !validJob(job)) return false;
  if (action.type === "review") {
    return !!job && job.status === "pending" && Date.now() < job.expiresAtMs
      && sameScope(action.selection, job.selection) && sameRoute(action.route, job.route);
  }
  const old = previous?.job;
  if (action.type === "clear") return old?.review === action.review && !job;
  if (!old) return action.type === "status";
  if (!job || old.review !== job.review || !sameScope(job.selection, old.selection) || !sameRoute(job.route, old.route)
    || job.expiresAtMs !== old.expiresAtMs || job.bytes < old.bytes || job.pages < old.pages) return false;
  if (action.type === "status") {
    if (old.status === "cancelling") return job.status === "cancelling" || job.status === "cancelled";
    if (old.status === "reading") return job.status !== "pending" && job.status !== "expired";
    if (old.status === "pending") return job.status === "pending" || job.status === "expired";
    return sameStatement(old, job);
  }
  if (action.review !== job.review) return false;
  if (action.type === "cancel") return job.status === "cancelled" || job.status === "cancelling";
  return old.status === "pending" && (action.type === "exercise") === !!view.previewOnly
    && (job.status === "reading" || job.status === "ready" || job.status === "failed")
    && sameRoute(view.route, job.route);
}

// Save the comparison only, never the submitted administrator key. A lost
// start or cancel reply can be recovered by a status read, never a replay.
export type CostRecheck = { previous: CostView; action: CheckAction };

export function costRecheck(previous: CostView, action: CostAction): CostRecheck {
  return { previous, action: action.type === "start" ? { type: "start", review: action.review } : action };
}

export function recoveredReport(next: CostView, check: CostRecheck) {
  const { previous, action } = check;
  if (next.job && action.type === "review") {
    return currentReport(next, previous.generation, action, previous);
  }
  if (currentReport(next, previous.generation, { type: "status" }, previous)) return true;
  return action.type !== "status" && currentReport(next, previous.generation, action, previous);
}

export async function costReport(generation: string, command: CostAction, previous?: CostView) {
  if ((command.type === "exercise" && !previous?.previewOnly) || (command.type === "start" && (previous?.previewOnly
    || previous?.job?.status !== "pending" || previous.job.review !== command.review || Date.now() >= previous.job.expiresAtMs
    || !providerKey(previous.job.selection.provider, command.key)))) throw new Error();
  const view = await invoke<CostView>("orchestration_cost_report", { request: { generation, command } });
  if (!currentReport(view, generation, command, previous)) throw new Error();
  return view;
}
