import { canDelegate, delegateScope, validDelegateBudget } from "./delegatePlan";
import type { OrchestrationTask } from "./ipc";
import { safeModelText } from "./plainModelText";

interface ExistingTask {
  taskId: string;
  state: "ready" | "running";
}

export interface AlternateCoordinator {
  review: string;
  targetAgentId: "Claude Code" | "Codex";
  signedLogin: boolean;
}

interface CompletedTask {
  taskId: string;
  state: "completed";
  settledNano: string;
}

export type CoordinatorBranch = (ExistingTask | CompletedTask) & {
  agentId?: AlternateCoordinator["targetAgentId"];
  leaf: ExistingTask | CompletedTask | null;
  unusedAssignment?: true;
};

export interface SubCoordinator {
  siblings?: CoordinatorBranch[];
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

type HistoryBranch = CoordinatorBranch & { settlementOrder?: "childFirst" | "coordinatorFirst" };

export type CoordinatorHistory = Omit<SubCoordinator, "review" | "siblings"> & {
  branches: HistoryBranch[];
  branchCount: number;
  reason: "coordinatorFirst" | "budget" | "branchLimit";
};

const commonFields = ["parentTaskId", "runId", "agentId", "dispatchId", "revision",
  "turnNano", "committedNano", "limitNano", "expiresAtMs"];
const fields = ["review", ...commonFields];
const historyFields = ["branches", "branchCount", "reason", ...commonFields];
const id = (value: unknown): value is string => typeof value === "string" && /^[a-zA-Z0-9_-]{1,128}$/.test(value);
const positive = (value: unknown): value is string => typeof value === "string" && /^[1-9][0-9]{0,17}$/.test(value);

function alternateAgent(source: string) {
  return source === "Codex" ? "Claude Code" : source === "Claude Code" ? "Codex" : null;
}

export function alternateOffer(task: OrchestrationTask, view: SubCoordinator, capabilities: string[]) {
  const next = task.alternateCoordinator;
  if (Object.hasOwn(task, "coordinatorHistory") || !capabilities.includes("delegate.alternateCoordinator") || !next || typeof next !== "object"
    || Array.isArray(next) || Object.keys(next).length !== 3
    || !["review", "targetAgentId", "signedLogin"].every((key) => Object.hasOwn(next, key))
    || task.agentId !== view.agentId || view !== (task.subCoordinator ?? task.additionalCoordinator)
    || typeof next.targetAgentId !== "string" || next.targetAgentId !== alternateAgent(view.agentId)
    || typeof next.review !== "string" || !/^[a-f0-9]{64}$/.test(next.review)
    || next.review === view.review || typeof next.signedLogin !== "boolean") return null;
  return next;
}

function reviewedBranches(root: string, rows: HistoryBranch[], agent: string, capabilities: string[], history = false) {
  const canChange = capabilities.includes("delegate.alternateCoordinator");
  const canSettle = capabilities.includes("delegate.settledLeaf");
  if (!Array.isArray(rows) || rows.length < 1 || rows.length > (history ? 8 : 7)) return null;
  const seen = new Set([root]);
  let awaitingChild = 0;
  let completed = 0;
  let charged = 0n;
  function add(entry: NonNullable<CoordinatorBranch["leaf"]>, keys: string[], settled = false) {
    if (!entry || typeof entry !== "object" || Array.isArray(entry) || Object.keys(entry).length !== keys.length
      || !keys.every((key) => Object.hasOwn(entry, key))
      || typeof entry.taskId !== "string" || !/^task-[a-f0-9]{32}$/.test(entry.taskId)
      || seen.has(entry.taskId)
      || (settled ? entry.state !== "completed" : entry.state !== "running" && entry.state !== "ready")) return false;
    seen.add(entry.taskId);
    return true;
  }
  for (const branch of rows) {
    const different = branch && Object.hasOwn(branch, "agentId");
    if (different && (!canChange || typeof branch.agentId !== "string" || branch.agentId !== alternateAgent(agent))) return null;
    const keys = ["taskId", "state", "leaf", ...(different ? ["agentId"] : [])];
    if (branch?.state === "completed") {
      const unused = Object.hasOwn(branch, "unusedAssignment");
      if (history && !unused) {
        if (branch.settlementOrder !== "coordinatorFirst" && branch.settlementOrder !== "childFirst") return null;
        keys.push("settlementOrder");
      }
      if (!canSettle || !capabilities.includes("delegate.closedBranch")
        || (unused ? branch.unusedAssignment !== true || branch.leaf !== null
          || !capabilities.includes("delegate.unusedAssignment") : branch.leaf?.state !== "completed")
        || !add(branch, [...keys, "settledNano", ...(unused ? ["unusedAssignment"] : [])], true)
        || (branch.settledNano !== "0" && !positive(branch.settledNano))) return null;
      charged += BigInt(branch.settledNano);
      completed++;
    } else if (!add(branch, keys)) return null;
    if (branch.leaf === null) {
      if (branch.state !== "completed") awaitingChild++;
      continue;
    }
    if (branch.state === "ready") return null;
    const leaf = branch.leaf;
    if (leaf?.state === "completed") {
      if (!canSettle || !add(leaf, ["taskId", "state", "settledNano"], true)
        || (leaf.settledNano !== "0" && !positive(leaf.settledNano))) return null;
      charged += BigInt(leaf.settledNano);
      completed++;
    } else if (!add(leaf, ["taskId", "state"])) return null;
  }
  return { held: BigInt(seen.size - completed), charged, needed: BigInt(2 + awaitingChild) };
}

function validParent(task: OrchestrationTask, view: CoordinatorHistory | SubCoordinator, capabilities: string[], now: number) {
  if (!canDelegate(task.agentId, capabilities) || !capabilities.includes("delegate.status")
    || !capabilities.includes("delegate.subCoordinator") || task.parentTaskId != null
    || task.planOnly !== false || task.slotHeld !== true || task.state !== "running" || task.attemptCount !== 1
    || task.dispatchState !== "active" || task.acpBackground || !id(view.parentTaskId) || !id(view.dispatchId)
    || !id(view.runId) || !positive(view.revision) || task.id !== view.parentTaskId || task.runId !== view.runId
    || task.revision !== view.revision || task.agentId !== view.agentId || task.activeDispatchId !== view.dispatchId
    || !Number.isSafeInteger(view.expiresAtMs) || view.expiresAtMs <= now
    || view.expiresAtMs > now + 86_400_000 || !positive(view.committedNano)) return false;
  const budget = { limitNano: view.limitNano, turnNano: view.turnNano, childStatus: true as const };
  return validDelegateBudget(budget) && delegateScope(task.requestedScope, budget);
}

export function coordinatorHistory(task: OrchestrationTask | undefined, capabilities: string[], now = Date.now()) {
  const view = task?.coordinatorHistory;
  if (!task || !view || typeof view !== "object" || Array.isArray(view)
    || Object.keys(view).length !== historyFields.length || !historyFields.every((key) => Object.hasOwn(view, key))
    || ["subCoordinator", "additionalCoordinator", "alternateCoordinator"].some((key) => Object.hasOwn(task, key))
    || !capabilities.includes("delegate.coordinatorHistory") || !capabilities.includes("delegate.additionalCoordinator")
    || !validParent(task, view, capabilities, now) || !Array.isArray(view.branches)
    || view.branches.length !== view.branchCount) return null;
  const capacity = reviewedBranches(task.id, view.branches, view.agentId, capabilities, true);
  const turn = BigInt(view.turnNano);
  const committed = BigInt(view.committedNano);
  const limit = BigInt(view.limitNano);
  if (!capacity || committed !== capacity.held * turn + capacity.charged || committed > limit) return null;
  const reason = view.branches.some((row) => row.settlementOrder === "coordinatorFirst") ? "coordinatorFirst"
    : view.branchCount === 8 ? "branchLimit" : committed + capacity.needed * turn > limit ? "budget" : null;
  return reason && reason === view.reason ? view : null;
}

function writable(view: SubCoordinator, additional: boolean) {
  return !!view && typeof view === "object" && !Array.isArray(view)
    && Object.hasOwn(view, "siblings") === additional && Object.keys(view).length === fields.length + Number(additional)
    && fields.every((key) => Object.hasOwn(view, key))
    && typeof view.review === "string" && /^[a-f0-9]{64}$/.test(view.review)
    && (!additional || (Array.isArray(view.siblings)
      && view.siblings.every((row) => row && !Object.hasOwn(row, "settlementOrder"))));
}

export function subCoordinatorOffer(task: OrchestrationTask | undefined, capabilities: string[], now = Date.now()) {
  const additional = task?.additionalCoordinator !== undefined;
  const view = additional ? task?.additionalCoordinator : task?.subCoordinator;
  if (additional && (task?.subCoordinator !== undefined || !capabilities.includes("delegate.additionalCoordinator"))) return null;
  if (!task || Object.hasOwn(task, "coordinatorHistory") || !view || !writable(view, additional)
    || !validParent(task, view, capabilities, now)) return null;
  const turn = BigInt(view.turnNano);
  const committed = BigInt(view.committedNano);
  const capacity = additional ? reviewedBranches(task.id, view.siblings!, view.agentId, capabilities)
    : { held: 1n, charged: 0n, needed: 2n };
  return capacity && committed >= capacity.held * turn + capacity.charged
    && committed + capacity.needed * turn <= BigInt(view.limitNano) ? view : null;
}

export function validCoordinatorTitle(text: string) {
  return safeModelText(text, 512) && text === text.trim() && !/[\t\r\n\u2028\u2029\ud800-\udfff]/u.test(text)
    && !/(?:password|passwd|secret|token|api[_-]?key|access[_-]?key|authorization|cookie)["']?\s*[:=]\s*\S/i.test(text)
    && !/\b(?:bearer|basic)\s+\S+|vault:|:\/\/[^/\s@]+:[^/\s@]+@|(?:gh[pousr]_|sk-|xox[baprs]-|AKIA|ASIA)[\w-]{8,}/i.test(text)
    && !/\beyJ[\w-]{6,}\.[\w-]{8,}\.[\w-]{8,}/.test(text);
}

export function coordinatorParameters(view: SubCoordinator, title: string, alternate?: AlternateCoordinator) {
  if (!writable(view, !!view.siblings)) throw new TypeError("Invalid assignment review");
  return {
    runId: view.runId, parentTaskId: view.parentTaskId, agentId: alternate?.targetAgentId ?? view.agentId, title,
    requestedScope: ["worktree:read", "delegate.task"],
    spec: { delegateUnder: {
      review: view, confirmed: true, oneReadOnlyChild: true, ...(view.siblings ? { reviewedSiblings: true } : {}),
      ...(view.siblings?.some((row) => row.state === "completed" || row.leaf?.state === "completed")
        ? { reviewedSettlements: true } : {}),
      ...(view.siblings?.some((row) => row.state === "completed" && !!row.leaf) ? { reviewedClosedBranches: true } : {}),
      ...(view.siblings?.some((row) => row.unusedAssignment) ? { reviewedUnusedAssignments: true } : {}),
      ...(alternate ? { alternate, approvedAgent: true, approvedLogin: true } : {}),
    } },
  };
}

export function coordinatorReceipt(
  raw: unknown, id: string, parent: string, siblings?: CoordinatorBranch[], existing?: ReadonlySet<string>,
) {
  const response = raw as { ok?: boolean; requestId?: string; error?: { code?: string };
    result?: { taskId?: string; state?: string }; seq?: string; next?: string };
  const exact = (value: unknown, fields: string[]) => value && typeof value === "object" && !Array.isArray(value)
    && Object.keys(value).length === fields.length && fields.every((field) => Object.hasOwn(value, field));
  if (!response || response.requestId !== id) return "uncertain";
  if (response.ok === false && exact(response, ["requestId", "ok", "error"])
    && (response.error?.code === "SCOPE_DENIED" || response.error?.code === "PREVIEW_STALE")) return "denied";
  const result = response.result;
  return response.ok === true && exact(response, ["requestId", "ok", "seq", "result", "next"])
    && positive(response.seq) && response.next === "claim_or_observe"
    && result && exact(result, ["taskId", "state"]) && result.state === "ready" && typeof result.taskId === "string"
    && /^task-[a-f0-9]{32}$/.test(result.taskId) && result.taskId !== parent && !existing?.has(result.taskId)
    && !siblings?.some((row) => row.taskId === result.taskId || row.leaf?.taskId === result.taskId) ? "created" : "uncertain";
}
