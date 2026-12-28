// Explicit browser projection. An account change needs a native writer and
// provisioned signatures. Never fabricate a successful change in preview.
export function accountFixture(args: Record<string, unknown>, generation: string) {
  const request = args.request as Record<string, unknown> | undefined;
  if (new URLSearchParams(window.location.search).get("fleetFixture") !== "account-review"
    || request?.generation !== generation || request.activate !== undefined
    || !["claude-code", "codex"].includes(String(request.provider))) {
    throw new Error("Native account review required");
  }
  const provider = request.provider;
  const items = ["a", "b"].map((digit, i) => ({
    slotRef: digit.repeat(64),
    accountAlias: digit.repeat(16),
    instanceAlias: String(i + 1).repeat(16),
    credentialGeneration: String(i + 3),
    active: i === 0,
    modelBroker: i === 1,
    ceiling: i === 1 ? { requestNanoUsd: "250000000", requests: 3, totalNanoUsd: "750000000" } : null,
  }));
  return { generation, provider, review: "c".repeat(64), unavailable: 1,
    requiresSelection: provider === "codex", items: provider === "codex" ? [] : items };
}

export function modelFixture(args: Record<string, unknown>, generation: string) {
  const request = args.request as Record<string, unknown> | undefined;
  const mode = new URLSearchParams(window.location.search).get("fleetFixture");
  if ((mode !== "model-review" && mode !== "model-exercise")
    || request?.generation !== generation || request.dispatchId !== "disp-141" || request.answer !== undefined) {
    throw new Error("Native model approval required");
  }
  const model = "claude-example";
  return {
    previewOnly: true, exercise: mode === "model-exercise", generation, dispatchId: "disp-141", taskId: "T-141",
    status: "pending", operationId: "10000000-0000-4000-8000-000000000000", review: "a".repeat(64),
    ceiling: { requestNanoUsd: "250000000", requests: 3, totalNanoUsd: "750000000" },
    model, accountAlias: "b".repeat(16), endpoint: "https://api.anthropic.com/v1/messages",
    expiresAtMs: Date.now() + 120000, route: { mode: "settings" }, beta: null,
    body: JSON.stringify({ model, max_tokens: 128, messages: [{ role: "user", content: "Disposable QA request" }] }),
  };
}
