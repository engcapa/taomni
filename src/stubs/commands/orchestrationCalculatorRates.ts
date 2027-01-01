// Browser-only examples. They do not load a module or authorize native IPC.
import type { OrchestrationResponse, OrchestrationSubscriptionSnapshot } from "../../lib/orchestration/ipc";

const binding = {
  moduleId: "taomni-plugin-calculator",
  pluginSlug: "calculator",
  version: "0.1.2",
  command: "calculator/rates/read",
  operationKind: "read_data",
} as const;
interface Example {
  subscriptionId: string;
  reviews: Set<string>;
  reads: number;
  offer?: { operationId: string; confirmationId: string; expiresAtMs: number };
}
let example: Example | undefined;

export function resetCalculatorExample() {
  example = undefined;
}

export function subscribeCalculatorExample(snapshot: OrchestrationSubscriptionSnapshot) {
  snapshot.subscriptionId = "sub-" + crypto.randomUUID().replaceAll("-", "");
  snapshot.windowLabel = "main";
  snapshot.capabilities = [...(snapshot.capabilities ?? []), "plugin.calculatorRates"];
  example = { subscriptionId: snapshot.subscriptionId, reviews: new Set(), reads: 0 };
}

export function calculatorExample(
  params: Record<string, unknown>,
  requestId: string,
  seq: number,
): OrchestrationResponse {
  const denied = () => ({
    ok: false, requestId,
    error: { code: "TOOL_UNAVAILABLE", retryable: false, messageKey: "orch.error.previewOnly" },
  });
  const state = example;
  const operationId = params.operationId;
  const query = new URLSearchParams(window.location.search);
  if (!state || query.get("fleetFixture") !== "calculator-rates"
    || params.subscriptionId !== state.subscriptionId || params.action !== "plugin.invoke"
    || typeof operationId !== "string" || Object.keys(params).length !== (params.phase === "confirm" ? 11 : 9)
    || Object.entries(binding).some(([key, value]) => value !== params[key])) return denied();
  const response = (phase: string, payload: Record<string, unknown> = {}) => ({
    ok: true, requestId, seq: String(seq), result: { ...binding, operationId, phase, ...payload },
  });
  if (params.phase === "cancel") {
    state.reviews.add(operationId);
    if (state.offer?.operationId === operationId) state.offer = undefined;
    return response("cancelled");
  }
  if (params.phase === "review") {
    if (state.reviews.has(operationId) || query.get("rates") === "disabled") return denied();
    state.reviews.add(operationId);
    const offer = { operationId, confirmationId: crypto.randomUUID(), expiresAtMs: Date.now() + 45_000 };
    state.offer = offer;
    return response("review", offer);
  }
  if (params.phase !== "confirm" || params.approved !== true || state.offer?.operationId !== operationId
    || params.confirmationId !== state.offer.confirmationId || state.offer.expiresAtMs <= Date.now()) return denied();
  state.offer = undefined;
  const mode = query.get("rates");
  const read = state.reads++;
  if (mode === "empty" || (mode === "cycle" && read === 1)) return response("checked", { snapshot: null });
  const snapshot = { base: "EUR", date: "2026-11-30", currencyCount: 8 };
  if (mode === "changed" || (mode === "cycle" && read === 2)) {
    return response("checked", { snapshot, version: "0.1.1" });
  }
  return response("checked", { snapshot });
}
