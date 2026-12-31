// Explicit browser projections for review and rejection. A real request,
// account switch or report receipt always requires the signed native owner.
const ceiling = { requests: 1, requestNanoUsd: "30000000", totalNanoUsd: "30000000" };

export function deepSeekAccount(request: Record<string, unknown> | undefined, generation: string) {
  if (request?.provider !== "deepseek" || request.generation !== generation || Object.keys(request).length !== 2) {
    throw new Error("Native account required");
  }
  return {
    generation, provider: "deepseek", review: "a".repeat(64), requiresSelection: false, unavailable: 0,
    items: [{
      slotRef: "d".repeat(64), accountAlias: "e".repeat(16), instanceAlias: "a".repeat(16),
      credentialGeneration: "2", active: true, modelBroker: true, ceiling,
    }],
  };
}

export function deepSeekView(
  request: Record<string, unknown> | undefined,
  generation: string,
  result: boolean,
  expires: number,
) {
  if (request?.generation !== generation || request.dispatchId !== "disp-141" || Object.keys(request).length !== 2) {
    throw new Error("Native owner decision required");
  }
  const info = {
    generation, dispatchId: "disp-141", taskId: "T-141", provider: "deepseek", model: "deepseek-flash",
    operationId: "20000000-0000-4000-8000-000000000000", accountAlias: "e".repeat(16), expiresAtMs: expires,
  };
  if (result) {
    return { ...info, status: "deepSeekResult", review: "b".repeat(64), revision: "4",
      text: "Disposable answer. <strong>Plain text only</strong>" };
  }
  return {
    ...info, status: "pending", previewOnly: true, review: "d".repeat(64), route: { mode: "settings" },
    ceiling, endpoint: "https://api.deepseek.com/chat/completions", responseStream: false,
    verifiedBytes: 0, availabilityCheck: false, beta: null,
    body: JSON.stringify({
      model: info.model, messages: [{ role: "user", content: "Disposable API objective" }],
      max_tokens: 256, thinking: { type: "disabled" }, stream: false,
    }),
  };
}
