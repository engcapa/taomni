import { orchestrationRequest, type OrchestrationResponse } from "./ipc";
import { singleResult } from "./singleResult";

// Explicit v1 failures from the Core contract. Unknown outcomes (including
// transport failures) require a new status read before claiming rejection.
const rejections = new Set([
  "INVALID_INPUT", "UNAUTHORIZED", "NOT_FOUND", "RUN_BUSY", "DAG_CYCLE", "SCOPE_DENIED", "TASK_NOT_READY",
  "DISPATCH_FENCED", "STALE_REVISION", "IDEMPOTENCY_PARAM_MISMATCH", "CONFLICT", "EXPIRED", "OWNER_CHANGED",
  "PREVIEW_STALE", "HUMAN_REQUIRED", "ANCHOR_OUTDATED", "RESYNC_REQUIRED", "PROFILE_CHANGED", "VAULT_LOCKED",
  "INTERACTIVE_REQUIRED", "TOOL_UNAVAILABLE", "OUTPUT_BLOCKED", "STORE_BUSY", "RUNTIME_UNAVAILABLE",
]);

function rejected<T>(reply: OrchestrationResponse<T>, id: string) {
  const error = reply?.error;
  return reply?.ok === false && reply.requestId === id && Object.keys(reply).length === 3
    && error != null && rejections.has(error.code)
    && Object.keys(error).length === (Object.hasOwn(error, "details") ? 4 : 3)
    && typeof error.retryable === "boolean" && typeof error.messageKey === "string" && error.messageKey.length > 0;
}

// Ordinary budget.set only acknowledges the target and limit. Renewal,
// balance and history results each have a separate verifier in their caller.
function limitReceipt(value: unknown, scope: unknown, limit: unknown) {
  if (!value || typeof value !== "object" || Array.isArray(value) || Object.keys(value).length !== 2) return false;
  return typeof scope === "string" && "scopeKey" in value && value.scopeKey === scope
    && typeof limit === "string" && "limitNano" in value && value.limitNano === limit;
}

// A grant, balance and archive can be identical across separate requests.
// Match the transport receipt before validating the scope-specific payload.
export async function budgetRequest<T>(
  command: "budget.status" | "budget.set",
  params: Record<string, unknown>,
) {
  const id = "budget-" + crypto.randomUUID();
  const { scopeKey, limitNano, renewExpectedResetAtMs } = params;
  const plainLimit = command === "budget.set" && renewExpectedResetAtMs === undefined;
  const response = await orchestrationRequest<T>(command, params, id);
  if (rejected(response, id)) return response;
  if (!singleResult(response, id) || (plainLimit && !limitReceipt(response.result, scopeKey, limitNano))) {
    throw new Error("Unconfirmed budget response");
  }
  return response;
}

// Do not put an arbitrary transport message or backend detail in a budget dialog.
export function budgetRejection(key?: string) {
  switch (key) {
    case "orch.error.budgetClosingChanged": return "orchestration.budgetClosingChanged";
    case "orch.error.budgetFundingRestricted": return "orchestration.limitedBlocked";
    case "orch.error.budgetResetRequired": return "orchestration.budgetResetRequired";
    case "orch.error.budgetPreviousPeriodUnresolved": return "orchestration.budgetPreviousPeriodUnresolved";
    case "orch.error.budgetActorRecoveryRequired": return "orchestration.budgetActorRecoveryRequired";
    case "orch.error.budgetExceeded": return "orchestration.overLimit";
    case "orch.error.previewOnly": return "orchestration.budgetPreviewOnly";
    default: return "orchestration.budgetRejected";
  }
}
