import { canDelegate, delegateScope, validDelegateBudget } from "./delegatePlan";
import type { OrchestrationTask } from "./ipc";
import { safeModelText } from "./plainModelText";

export interface SubCoordinator {
  review: string;
  parentTaskId: string;
  runId: string;
  agentId: string;
  dispatchId: string;
  revision: string;
  turnNano: string;
  committedNano: string;
  limitNano: string;
  expiresAtMs: number;
}

const fields = ["review", "parentTaskId", "runId", "agentId", "dispatchId", "revision",
  "turnNano", "committedNano", "limitNano", "expiresAtMs"];
const id = (value: unknown): value is string => typeof value === "string" && /^[a-zA-Z0-9_-]{1,128}$/.test(value);
const positive = (value: unknown): value is string => typeof value === "string" && /^[1-9][0-9]{0,17}$/.test(value);

export function subCoordinatorOffer(task: OrchestrationTask | undefined, capabilities: string[], now = Date.now()) {
  const view = task?.subCoordinator;
  if (!task || !view || typeof view !== "object" || Array.isArray(view)
    || Object.keys(view).length !== fields.length || !fields.every((key) => Object.hasOwn(view, key))
    || !canDelegate(task.agentId, capabilities) || !capabilities.includes("delegate.status")
    || !capabilities.includes("delegate.subCoordinator") || task.parentTaskId != null
    || task.planOnly !== false || task.slotHeld !== true || task.state !== "running" || task.attemptCount !== 1
    || task.dispatchState !== "active" || task.acpBackground || !id(view.parentTaskId) || !id(view.dispatchId)
    || !id(view.runId) || !positive(view.revision) || task.id !== view.parentTaskId || task.runId !== view.runId
    || task.revision !== view.revision || task.agentId !== view.agentId || task.activeDispatchId !== view.dispatchId
    || typeof view.review !== "string" || !/^[a-f0-9]{64}$/.test(view.review) || !Number.isSafeInteger(view.expiresAtMs)
    || view.expiresAtMs <= now || view.expiresAtMs > now + 86_400_000 || !positive(view.committedNano)) return null;
  const budget = { limitNano: view.limitNano, turnNano: view.turnNano, childStatus: true as const };
  if (!validDelegateBudget(budget) || !delegateScope(task.requestedScope, budget)) return null;
  const turn = BigInt(view.turnNano);
  const committed = BigInt(view.committedNano);
  return committed >= turn && committed + 2n * turn <= BigInt(view.limitNano) ? view : null;
}

export function validCoordinatorTitle(text: string) {
  return safeModelText(text, 512) && text === text.trim() && !/[\t\r\n\u2028\u2029\ud800-\udfff]/u.test(text)
    && !/(?:password|passwd|secret|token|api[_-]?key|access[_-]?key|authorization|cookie)["']?\s*[:=]\s*\S/i.test(text)
    && !/\b(?:bearer|basic)\s+\S+|vault:|:\/\/[^/\s@]+:[^/\s@]+@|(?:gh[pousr]_|sk-|xox[baprs]-|AKIA|ASIA)[\w-]{8,}/i.test(text)
    && !/\beyJ[\w-]{6,}\.[\w-]{8,}\.[\w-]{8,}/.test(text);
}

export function coordinatorParameters(view: SubCoordinator, title: string) {
  return {
    runId: view.runId, parentTaskId: view.parentTaskId, agentId: view.agentId, title,
    requestedScope: ["worktree:read", "delegate.task"],
    spec: { delegateUnder: { review: view, confirmed: true, oneReadOnlyChild: true } },
  };
}

export function coordinatorReceipt(raw: unknown, id: string, parent: string) {
  const response = raw as { ok?: boolean; requestId?: string; error?: { code?: string };
    result?: { taskId?: string; state?: string }; seq?: string; next?: string };
  if (!response || response.requestId !== id) return "uncertain";
  if (response.ok === false && !response.result && !response.seq
    && (response.error?.code === "SCOPE_DENIED" || response.error?.code === "PREVIEW_STALE")) return "denied";
  const result = response.result;
  return response.ok === true && !response.error && positive(response.seq) && response.next === "claim_or_observe"
    && result && Object.keys(result).length === 2 && result.state === "ready" && typeof result.taskId === "string"
    && /^task-[a-f0-9]{32}$/.test(result.taskId) && result.taskId !== parent ? "created" : "uncertain";
}
