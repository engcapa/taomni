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
  }));
  return { generation, provider, review: "c".repeat(64), unavailable: 1,
    requiresSelection: provider === "codex", items: provider === "codex" ? [] : items };
}
