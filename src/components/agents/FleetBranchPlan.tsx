import { useLayoutEffect, useState } from "react";
import type { OrchestrationRun, OrchestrationTask } from "../../lib/orchestration/ipc";
import { branchList } from "../../lib/orchestration/branchList";
import { useT } from "../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";

export function useBranchApproval(task: OrchestrationTask | undefined, run: OrchestrationRun | undefined, busy: boolean) {
  const t = useT();
  const [decision, setDecision] = useState<string>();
  const epoch = vault((s) => s.securityEpoch);
  const locked = vault((s) => s.requiresUnlock || s.transitionPending || s.state === "locked");
  const generation = fleet((s) => s.generation);
  const eligible = fleet((s) => s.connected && s.windowLabel === "main" && s.capabilities.includes(branchList)
    && s.capabilities.includes("run.plan") && s.error !== "orch.error.branchListReceiptMissing");
  const requested = task?.planOnly && task.requestedScope?.includes(branchList);
  const binding = requested && task && run?.state === "active" && eligible && !locked && generation
    && run.id === task.runId && run.projectId.startsWith("/") && task.requestedScope?.length === 2
    && task.requestedScope.includes("worktree:read") && run.leadAgent === task.agentId
    && (task.agentId === "Claude Code" || task.agentId === "Codex")
    ? JSON.stringify([generation, epoch, run.id, run.projectId, run.baseRef, task.id, task.revision, task.agentId]) : undefined;
  useLayoutEffect(() => { setDecision(undefined); }, [binding]);
  const approved = !!binding && decision === binding;
  const control = requested ? binding && run ? <label className="flex min-h-6 items-start gap-2 break-words">
    <input type="checkbox" className="taomni-checkbox" data-testid="fleet-approve-branches" checked={approved}
      disabled={busy} onChange={(event) => setDecision(event.target.checked ? binding : undefined)} />
    <span className="min-w-0 break-all">{t("orchestration.branchesApprove", { project: run.projectId, base: run.baseRef })}</span>
  </label> : <p role="alert">{t("orchestration.branchesMissing")}</p> : null;
  return { control, approved, pending: !!requested && !approved };
}
