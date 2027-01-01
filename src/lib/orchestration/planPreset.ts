import { catalogTransport } from "./agentCatalog";
import type { OrchestrationRun, OrchestrationTask } from "./ipc";

// A catalog name does not carry a PTY binding, ACP connection or local inspection grant.
export function unavailablePreset(value: string) {
  if (typeof value !== "string") return;
  switch (catalogTransport(value)) {
    case "pty": return "orchestration.catalogPlanTerminalOnly" as const;
    case "acp_v2": return "orchestration.catalogPlanPreviewOnly" as const;
    case "builtin": return "orchestration.catalogPlanLocalOnly" as const;
  }
}

interface SavedPlan {
  runs: readonly Pick<OrchestrationRun, "id" | "leadAgent">[];
  tasks: readonly Pick<OrchestrationTask, "runId" | "agentId" | "planOnly" | "state">[];
}

// A single approval covers the whole pending plan, including later stages.
export function blockedPlanPreset(state: SavedPlan, runId: string) {
  const run = state.runs.find((row) => row.id === runId);
  const issue = run && unavailablePreset(run.leadAgent);
  if (issue) return issue;
  for (const task of state.tasks) {
    if (task.runId !== runId || !task.planOnly || (task.state !== "ready" && task.state !== "pending")) continue;
    const reason = unavailablePreset(task.agentId);
    if (reason) return reason;
  }
}
