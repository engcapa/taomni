import { validId } from "./artifactRetirement";
import { fields, time, uuid } from "./workerOperation";

type Policy = { auditDays: number; usageDays: number; contentDays: number };
export type RetentionDraft = Record<keyof Policy, string>;
export type RetentionPreview = {
  runId: string;
  policy: Policy;
  previewId: string;
  expiresAtMs: number;
  items: { id: string; kind: "audit" | "usage" | "message" | "snapshot" | "history" }[];
  protectedWorktrees: { id: string; artifactRef: string | null }[];
  protectedSnapshots: number;
  protectedUsage: number;
  unverifiedHistory: number;
  index: "transient";
  backupsChanged: false;
  more: boolean;
};
export type RetentionReceipt = {
  runId: string; mode: "policy" | "apply"; expired: number;
  policy?: Policy; more?: boolean; digest?: string;
  historyIntent?: string; executeBefore?: number; historyAfter?: string;
};
export const defaults = { auditDays: 90, usageDays: 92, contentDays: 30 };
export const annual = { auditDays: 365, usageDays: 365, contentDays: 365 };
export const maxRetentionDays = 3650;
export const kinds = { audit: "retentionAudit", usage: "retentionUsage", message: "retentionMessage",
  snapshot: "retentionSnapshot", history: "retentionHistory" } as const;
const policyKeys = Object.keys(defaults) as (keyof Policy)[];
const count = (n: number) => Number.isSafeInteger(n) && n >= 0;
const digest = (v: unknown) => typeof v === "string" && /^[0-9a-f]{64}$/.test(v);

function validPolicy(policy: Policy | undefined): policy is Policy {
  return !!policy && fields(policy, 3) && policyKeys.every((key) =>
    count(policy[key]) && policy[key] >= defaults[key] && policy[key] <= maxRetentionDays);
}

export function retentionDraft(policy: Policy): RetentionDraft {
  return { auditDays: String(policy.auditDays), usageDays: String(policy.usageDays), contentDays: String(policy.contentDays) };
}

// Validate the full text before conversion. Truncating a paste or accepting
// an exponent can turn an invalid entry into a different retention decision.
export function validRetentionDays(key: keyof Policy, text: string) {
  return /^[1-9][0-9]{0,3}$/.test(text) && Number(text) >= defaults[key] && Number(text) <= maxRetentionDays;
}

export function customPolicy(draft: RetentionDraft): Policy | undefined {
  if (!policyKeys.every((key) => validRetentionDays(key, draft[key]))) return;
  return { auditDays: Number(draft.auditDays), usageDays: Number(draft.usageDays), contentDays: Number(draft.contentDays) };
}

export function policyChange(before: Policy, after: Policy) {
  if (policyKeys.some((key) => after[key] < before[key])) return "shorter";
  return policyKeys.some((key) => after[key] > before[key]) ? "longer" : "same";
}

function validTree(item: RetentionPreview["protectedWorktrees"][number]) {
  if (!fields(item, 2) || !validId(item.id)) return false;
  if (item.artifactRef === null) return true;
  if (!item.id.startsWith("wt-") || !validId(item.id.slice(3)) || typeof item.artifactRef !== "string") return false;
  const parts = item.artifactRef.split("/");
  return parts.length === 5 && validId(parts[3]) &&
    item.artifactRef === "refs/taomni/artifacts/" + parts[3] + "/" + item.id.slice(3);
}

export function validPreview(view: RetentionPreview | undefined, runId: string): view is RetentionPreview {
  const now = Date.now();
  if (!view || !fields(view, 12) || view.runId !== runId || !validId(runId) || !validPolicy(view.policy)
    || !uuid(view.previewId) || !time(view.expiresAtMs) || view.expiresAtMs <= now || view.expiresAtMs > now + 300_000
    || view.backupsChanged !== false || view.index !== "transient" || typeof view.more !== "boolean"
    || !count(view.protectedSnapshots) || !count(view.protectedUsage) || !count(view.unverifiedHistory)
    || !Array.isArray(view.items) || view.items.length > 100 || !Array.isArray(view.protectedWorktrees)
    || view.protectedWorktrees.length > 100) return false;
  // Core visits regular rows first, then at most 100 managed transcripts
  // on a separate page. A full page of skips can precede the first item.
  const history = view.items[0]?.kind === "history";
  if (view.unverifiedHistory > 100 - Number(history)
    || (view.unverifiedHistory > 0 && view.items.length > 0 && !history)
    || (view.more && !view.items.length && !view.unverifiedHistory)) return false;
  const order = ["message", "audit", "usage", "snapshot", "history"];
  let rank = 0;
  const seen = new Set<string>();
  for (const item of view.items) {
    if (!fields(item, 2) || typeof item.kind !== "string" || !Object.hasOwn(kinds, item.kind)
      || !digest(item.id) || (item.kind === "history" && view.items.length !== 1)) return false;
    const next = order.indexOf(item.kind);
    if (next < rank) return false;
    rank = next;
    const key = item.kind + item.id;
    if (seen.has(key)) return false;
    seen.add(key);
  }
  let previous = "";
  for (const item of view.protectedWorktrees) {
    if (!validTree(item) || item.id <= previous) return false;
    previous = item.id;
  }
  return true;
}

export function validReceipt(
  value: RetentionReceipt | undefined, view: RetentionPreview, policy?: Policy,
) {
  if (!value || value.runId !== view.runId) return false;
  if (policy) {
    const saved = value.policy;
    return fields(value, 4) && value.mode === "policy" && value.expired === 0
      && validPolicy(saved) && policyKeys.every((key) => saved[key] === policy[key]);
  }
  if (value.mode !== "apply" || !view.items.length || value.expired !== view.items.length
    || value.more !== view.more || !digest(value.digest)) return false;
  if (view.items[0].kind !== "history") return fields(value, 5);
  return fields(value, 8) && uuid(value.historyIntent) && value.executeBefore === view.expiresAtMs
    && (value.historyAfter === "" || uuid(value.historyAfter));
}
