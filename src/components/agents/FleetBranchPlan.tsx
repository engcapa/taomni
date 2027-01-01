import { useState } from "react";
import type { OrchestrationRun, OrchestrationTask } from "../../lib/orchestration/ipc";
import { branchList } from "../../lib/orchestration/branchList";
import { useT } from "../../lib/i18n";
import { branchPlanOwner } from "../../stores/branchPlanOwner";
import { useObservedOwner } from "./useObservedOwner";

export function useBranchApproval(task: OrchestrationTask | undefined, run: OrchestrationRun | undefined, busy: boolean) {
  const t = useT();
  const [decision, setDecision] = useState<string>();
  const requested = !!task?.planOnly && !!task.requestedScope?.includes(branchList);
  const { binding, current } = useObservedOwner(requested ? task?.id : undefined, branchPlanOwner);
  const approved = !!binding && binding === decision;
  const control = requested ? binding && run ? <label className="flex min-h-6 items-start gap-2 break-words">
    <input type="checkbox" className="taomni-checkbox" data-testid="fleet-approve-branches" checked={approved}
      disabled={busy} onChange={(event) => setDecision(event.target.checked && current() ? binding : undefined)} />
    <span className="min-w-0 break-all">{t("orchestration.branchesApprove", { project: run.projectId, base: run.baseRef })}</span>
  </label> : <p role="alert">{t("orchestration.branchesMissing")}</p> : null;
  return {
    control,
    approved,
    pending: requested && !approved,
    current: () => !requested || (approved && current()),
    consume: () => setDecision(undefined),
  };
}
