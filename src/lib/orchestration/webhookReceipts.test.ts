import { describe, expect, it } from "vitest";
import type { AutomationTrigger, OrchestrationResponse } from "./ipc";
import { supportsWebhookReview, webhookSummary, webhookTarget } from "./webhookReceipts";

const row: AutomationTrigger = {
  id: "deploy-1", projectId: "repo", enabled: true, kind: "webhook", objective: "Release review",
  timezone: "UTC", schedule: "webhook", blockedReason: null, budgetScopeKey: null,
  credentialRequirementPending: false, credentialReviewRequired: false,
};
const target = { triggerId: row.id, projectId: row.projectId, enabled: true, generation: "g" };
const counts = { blockedCredentials: 0, blockedBudget: 0, skippedOverlap: 0, fired: 0, expired: 0, unverified: 0 };
const snapshot = { total: 0, counts, checkedAtMs: 10000 };
const value = { ...target, ...snapshot };
const reply = { ok: true, requestId: "read", seq: "8", result: value };

describe("owner-only Webhook receipt review", () => {
  it("requires a matching list capability and a known Webhook registration", () => {
    const listing = { ...reply, result: { triggers: [row], webhookReview: { generation: "g" } } };
    expect(supportsWebhookReview(listing, "read", "g")).toBe(true);
    expect(supportsWebhookReview(listing, "read", "changed")).toBe(false);
    expect(supportsWebhookReview(listing, "other", "g")).toBe(false);
    expect(supportsWebhookReview({ ...listing, result: { triggers: [row] } }, "read", "g")).toBe(false);
    expect(supportsWebhookReview({ ...listing, next: "later" }, "read", "g")).toBe(false);
    expect(webhookTarget(row, "g")).toEqual(target);
    expect(webhookTarget({ ...row, kind: "cron" }, "g")).toBeUndefined();
    expect(webhookTarget({ ...row, id: "unsafe/id" }, "g")).toBeUndefined();
    expect(webhookTarget({ ...row, projectId: "" }, "g")).toBeUndefined();
  });

  it("distinguishes an empty registration and a complete count from unavailable data", () => {
    expect(webhookSummary(reply, "read", target)).toEqual(snapshot);
    const mixed = { ...snapshot, total: 6, counts: { ...counts, fired: 2, unverified: 3, skippedOverlap: 1 } };
    expect(webhookSummary({ ...reply, result: { ...target, ...mixed } }, "read", target)).toEqual(mixed);
    for (const change of [
      { ok: false }, { requestId: "other" }, { seq: undefined }, { seq: "08" },
      { seq: "18446744073709551616" }, { error: {} }, { next: "more" }, { result: null },
    ]) {
      expect(webhookSummary({ ...reply, ...change } as OrchestrationResponse<unknown>, "read", target)).toBeUndefined();
    }
  });

  it("never accepts another owner snapshot, unknown fields, an inconsistent sum or a partial breakdown", () => {
    for (const change of [
      { triggerId: "other" }, { projectId: "other" }, { enabled: false }, { generation: "other" },
      { checkedAtMs: 0 }, { checkedAtMs: 1.5 }, { checkedAtMs: 9e15 }, { deliveryId: "private" }, { total: 1 },
      { total: 0x100000000, counts: { ...counts, fired: 0x100000000 } }, { counts: {} }, { counts: [] },
      { counts: { ...counts, blockedCredentials: 1, fired: -1 } }, { counts: { ...counts, extra: 0 } },
      { counts: { ...counts, expired: "0" } }, { counts: { ...counts, blockedBudget: 0.5, fired: 0.5 } },
    ]) {
      expect(webhookSummary({ ...reply, result: { ...value, ...change } }, "read", target)).toBeUndefined();
    }
    const paused = { ...target, enabled: false };
    expect(webhookSummary({ ...reply, result: { ...snapshot, ...paused, total: 1,
      counts: { ...counts, blockedBudget: 1 } } }, "read", paused)).toBeUndefined();
  });
});
