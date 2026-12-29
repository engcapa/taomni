import type { PrPage, PrTarget } from "./prChecks";
import { fields, time, uuid } from "./workerOperation";

export const feedbackKinds = ["reviews", "discussion", "inline"] as const;
export type FeedbackKind = typeof feedbackKinds[number];
type Report = NonNullable<PrPage["report"]>;
type ReviewTotals = Report["reviews"];
type Review = Exclude<keyof ReviewTotals, "previous" | "unlinked">;
type Relation = "current" | "previous" | "unlinked" | "discussion";
type Visibility = "shown" | "empty" | "long" | "withheld" | "inactive" | "unrelated";

interface Entry {
  id: string;
  relation: Relation;
  review: Review | null;
  atMs: number | null;
  visibility: Visibility;
  text: string | null;
}

interface FeedbackRows {
  category: FeedbackKind;
  offset: number;
  total: number;
  next: number | null;
  rows: Entry[];
}

export interface FeedbackEnvelope {
  status: "feedback";
  target: PrTarget;
  ticket: string;
  head: string;
  observedAtMs: number;
  expiresAtMs: number;
  feedback: FeedbackRows;
}

export interface FeedbackPage extends FeedbackRows {
  ticket: string;
  seen: ReviewTotals;
}

const encoder = new TextEncoder();
const categories: Review[] = ["approved", "changesRequested", "commented", "dismissed", "other"];

function safeText(value: unknown) {
  if (typeof value !== "string" || !value.trim() || value.length > 512 || encoder.encode(value).length > 512
    || /[\p{Cc}\p{Cs}<>@[\]\\\u061c\u200b-\u200f\u2028-\u202e\u2060-\u206f\ufeff]/u.test(value.replace(/[\n\t]/g, ""))
    || /www\.|:\/\/|data:|javascript:|file:|mailto:|```|-----|gh[psuor]_|github_pat_|private key|access token|set-cookie|\/home\/|\/users\//i.test(value)
    || /\b(?:password|passwd|secret|token|api[_-]?key|client[_-]?secret|access[_-]?key|authorization|cookie)["']?\s*[:=]\s*\S/i.test(value)
    || /(?:bearer |basic |sk-ant-|sk-proj-|xoxb-|lease-|vault:)/i.test(value)) return false;
  return value.split(/[^a-zA-Z0-9_./+=-]/).every((v) => v.length <= 32 && v.replace(/\D/g, "").length < 12);
}

function permitted(row: Entry, kind: FeedbackKind) {
  if (kind === "reviews" ? !row.review || !categories.includes(row.review) : row.review !== null) return false;
  if (kind === "discussion" ? row.relation !== "discussion" : !["current", "previous", "unlinked"].includes(row.relation)) return false;
  if (row.visibility !== "shown" && row.text !== null) return false;
  if (row.relation === "unlinked" || row.relation === "previous") return row.visibility === "unrelated";
  if (row.review === "dismissed" || row.review === "other") return row.visibility === "inactive";
  if (row.visibility === "shown") return safeText(row.text);
  return ["empty", "long", "withheld"].includes(row.visibility);
}

export function feedbackCount(report: Report, kind: FeedbackKind) {
  if (kind === "inline") return report.inlineComments;
  if (kind === "discussion") return report.issueComments;
  return Object.values(report.reviews).reduce((a, b) => a + b, 0);
}

export function parseFeedback(
  value: FeedbackEnvelope, page: PrPage, kind: FeedbackKind, prior?: FeedbackPage, now = Date.now(),
): FeedbackPage {
  const report = page.report;
  if (!report || !fields(value, 7) || value.status !== "feedback" || value.head !== page.head
    || !uuid(value.ticket) || value.ticket !== report.ticket
    || value.observedAtMs !== report.observedAtMs || value.expiresAtMs !== report.expiresAtMs
    || now < value.observedAtMs || now >= value.expiresAtMs || !fields(value.target, 5)
    || value.target.repoId !== page.repoId || value.target.prNumber !== page.prNumber
    || value.target.taskId !== page.taskId || value.target.runId !== page.runId
    || value.target.generation !== page.generation || page.nextPollAtMs !== null || page.status !== "observed"
    || (prior && (prior.category !== kind || prior.next === null || prior.ticket !== value.ticket))) throw new Error();
  const section = value.feedback;
  const offset = prior?.next ?? 0;
  const total = feedbackCount(report, kind);
  const end = Math.min(offset + 8, total);
  if (!fields(section, 5) || section.category !== kind || section.total !== total || !Array.isArray(section.rows)
    || section.offset !== offset || section.rows.length !== end - offset
    || section.next !== (end < total ? end : null)) throw new Error();
  const seen = prior ? { ...prior.seen } : {
    approved: 0, changesRequested: 0, commented: 0, dismissed: 0, other: 0, previous: 0, unlinked: 0,
  };
  let last = prior ? BigInt(prior.rows.at(-1)!.id) : 18446744073709551616n;
  for (const row of section.rows) {
    if (!fields(row, 6) || typeof row.id !== "string" || !/^[1-9]\d{0,19}$/.test(row.id)
      || BigInt(row.id) >= last || (row.atMs !== null && !time(row.atMs)) || !permitted(row, kind)) throw new Error();
    last = BigInt(row.id);
    if (kind === "reviews" && row.review) {
      const category = row.relation === "previous" || row.relation === "unlinked" ? row.relation : row.review;
      if (++seen[category] > report.reviews[category]) throw new Error();
    }
  }
  return { ...section, ticket: value.ticket, seen };
}
