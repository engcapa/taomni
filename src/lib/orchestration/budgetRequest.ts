import { orchestrationRequest } from "./ipc";

// A grant, balance and archive can be identical across separate requests.
// Match the transport receipt before validating the scope-specific payload.
export async function budgetRequest<T>(
  command: "budget.status" | "budget.set",
  params: Record<string, unknown>,
) {
  const id = "budget-" + crypto.randomUUID();
  const response = await orchestrationRequest<T>(command, params, id);
  if (response.requestId !== id || typeof response.ok !== "boolean"
    || (response.ok ? response.error != null || response.result == null
      : response.result != null || !response.error || response.error.code === "IPC")) {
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
