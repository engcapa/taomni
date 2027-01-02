// Deliberately offline. This fixture contains only the projected totals and
// registration labels. No Webhook URL, request body or credential is needed.
let active = true;
let expired = 1;
let sequence = 35;

export function resetWebhookFixture() {
  active = true;
  expired = 1;
  sequence = 35;
}

export function webhookFixture(command: string, params: Record<string, unknown>, requestId: string) {
  const reject = { ok: false, requestId, error: { code: "PREVIEW_STALE", retryable: false, messageKey: "orch.error.previewStale" } };
  const reply = (result: object) => ({ ok: true, requestId, seq: String(++sequence), result });
  if (command === "trigger.register") {
    if (params.id !== "release-hook" || typeof params.enabled !== "boolean" || Object.keys(params).length !== 2) return reject;
    if (!params.enabled) expired = 4;
    active = params.enabled;
    return reply({ triggerId: "release-hook", enabled: active });
  }
  if (command !== "trigger.list") return undefined;
  const projectId = "release";
  if (Object.hasOwn(params, "webhookReceipts")) {
    const target = params.webhookReceipts as Record<string, unknown> | undefined;
    if (!target || target.triggerId !== "release-hook" || target.projectId !== projectId || target.enabled !== active
      || typeof target.generation !== "string" || Object.keys(target).length !== 4 || Object.keys(params).length !== 1) return reject;
    return reply({
      ...target, checkedAtMs: Date.UTC(2026, 6, 1, 12), total: 9,
      counts: { blockedCredentials: expired === 1 ? 1 : 0, blockedBudget: expired === 1 ? 2 : 0,
        skippedOverlap: 1, fired: 3, expired, unverified: 1 },
    });
  }
  const common = { projectId, timezone: "UTC", budgetScopeKey: null, blockedReason: null,
    credentialRequirementPending: false, credentialReviewRequired: false };
  return reply({
    triggers: [
      { ...common, id: "daily", kind: "cron", schedule: "0 9 * * *", objective: "Daily check", enabled: true },
      { ...common, id: "release-hook", kind: "webhook", schedule: "webhook", objective: "Release check", enabled: active },
    ],
    ...(params.webhookReview === true ? { webhookReview: { generation: params.generation } } : {}),
  });
}
