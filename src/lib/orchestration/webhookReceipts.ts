import type { AutomationTrigger, OrchestrationResponse } from "./ipc";
import { singleResult } from "./singleResult";

export interface ReviewList {
  triggers: AutomationTrigger[];
  webhookReview?: { generation: string };
}

export interface WebhookTarget {
  triggerId: string;
  projectId: string;
  enabled: boolean;
  generation: string;
}

const categories = ["blockedCredentials", "blockedBudget", "skippedOverlap", "fired", "expired", "unverified"] as const;
export interface WebhookSummary {
  checkedAtMs: number;
  total: number;
  counts: Record<typeof categories[number], number>;
}

function exact(value: unknown, names: readonly string[]): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value) && Object.keys(value).length === names.length
    && names.every((name) => Object.hasOwn(value, name));
}

// The original trigger list remains usable with older hosts. The additional
// read requires an explicit availability response from this main window.
export function supportsWebhookReview(reply: OrchestrationResponse<ReviewList>, requestId: string, generation: string) {
  return !!generation && singleResult(reply, requestId) && typeof reply.seq === "string"
    && exact(reply.result, ["triggers", "webhookReview"])
    && exact(reply.result.webhookReview, ["generation"]) && reply.result.webhookReview.generation === generation;
}

export function webhookTarget(row: AutomationTrigger, generation: string): WebhookTarget | undefined {
  if (row.kind !== "webhook" || !generation || typeof row.id !== "string" || !/^[a-zA-Z0-9_-]{1,128}$/.test(row.id)
    || typeof row.projectId !== "string" || !row.projectId.trim() || typeof row.enabled !== "boolean") return;
  return { triggerId: row.id, projectId: row.projectId, enabled: row.enabled, generation };
}

function count(value: unknown): value is number {
  return typeof value === "number" && Number.isInteger(value) && value >= 0 && value <= 0xffffffff;
}

export function webhookSummary(
  reply: OrchestrationResponse<unknown>, requestId: string, expected: WebhookTarget,
): WebhookSummary | undefined {
  if (!singleResult(reply, requestId) || typeof reply.seq !== "string") return;
  const value = reply.result;
  if (!exact(value, ["triggerId", "projectId", "enabled", "generation", "checkedAtMs", "total", "counts"])
    || value.triggerId !== expected.triggerId || value.projectId !== expected.projectId
    || value.generation !== expected.generation || value.enabled !== expected.enabled) return;
  const { checkedAtMs, total, counts } = value;
  if (typeof checkedAtMs !== "number" || !Number.isSafeInteger(checkedAtMs) || checkedAtMs <= 0 || checkedAtMs > 8.64e15
    || !count(total) || !exact(counts, categories)) return;
  let sum = 0;
  for (const name of categories) {
    const amount = counts[name];
    if (!count(amount)) return;
    sum += amount;
  }
  if (sum !== total || (!expected.enabled && (counts.blockedBudget || counts.blockedCredentials))) return;
  return { checkedAtMs, total, counts: counts as WebhookSummary["counts"] };
}
