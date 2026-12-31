// This is the signed account namespace. The generic ACP adapter has no
// independent billing authority, even when it has a Gemini display label.
const providers = ["claude-code", "codex", "google-gemini", "deepseek"] as const;
export type BillingProvider = (typeof providers)[number];

export function billingProvider(value: unknown): value is BillingProvider {
  return providers.some((name) => value === name);
}
