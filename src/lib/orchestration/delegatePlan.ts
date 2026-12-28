import type { OrchestrationTask } from "./ipc";

export interface DelegateBudget {
  limitNano: string;
  turnNano: string;
}

export interface DelegatePlan {
  budget: DelegateBudget;
  review: string;
}

export function canDelegate(agent: string, capabilities: string[]) {
  return capabilities.includes("delegate.plan") && capabilities.includes("run.plan")
    && ["Codex", "Claude Code", "ACP · Gemini", "acp-v2"].includes(agent);
}

export function validDelegateBudget(raw: unknown): raw is DelegateBudget {
  const budget = raw as DelegateBudget;
  const valid = (n: unknown) => typeof n === "string" && /^[1-9][0-9]{0,17}$/.test(n);
  return !!budget && Object.keys(budget).length === 2 && valid(budget.limitNano) && valid(budget.turnNano)
    && BigInt(budget.limitNano) >= 2n * BigInt(budget.turnNano);
}

export function delegationReview(task: OrchestrationTask | undefined) {
  const plan = task?.delegatePlan;
  return task && task.planOnly && !task.parentTaskId && task.requestedScope?.length === 2
    && task.requestedScope.includes("worktree:read") && task.requestedScope.includes("delegate.task")
    && !!plan && Object.keys(plan).length === 2 && validDelegateBudget(plan.budget)
    && typeof plan.review === "string" && /^[a-f0-9]{64}$/.test(plan.review) ? plan : null;
}

export function invalidDelegateReview(error: string | null) {
  return error === "orch.error.delegateReceiptMissing" || error === "orch.error.delegatePlanChanged";
}

export function delegateReceipt(raw: unknown, run: string, decision: string) {
  const reply = raw as { runId: string; decision: string; affectedTasks: number };
  return !!reply && reply.runId === run && reply.decision === decision && reply.affectedTasks === 1;
}
