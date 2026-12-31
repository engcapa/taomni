import type { OrchestrationUiState } from "./orchestrationStore";
import { useVaultStore } from "./vaultStore";
import { readPtyPresets, type PtyPreset } from "../lib/orchestration/ptyReview";
import type { OrchestrationTask } from "../lib/orchestration/ipc";

type State = OrchestrationUiState;
type Subscribe = (listener: () => void) => () => void;

export function ptyScopes(scopes?: string[]) {
  return scopes?.length === 2 && scopes.includes("worktree:read") && scopes.includes("pty.review");
}

export function terminalTask(task: OrchestrationTask | undefined) {
  return !!task && (task.agentId.startsWith("pty:") || task.requestedScope?.includes("pty.review") === true);
}

function descriptor(preset: PtyPreset) {
  return [preset.id, preset.name, preset.version, preset.peerRef, preset.maxInputs ?? 1,
    preset.viewport ?? false, preset.captureBytes ?? 0];
}

function owner(state: State) {
  const vault = useVaultStore.getState();
  if (!state.connected || state.windowLabel !== "main" || !state.generation || !state.subscriptionId
    || vault.state !== "unlocked" || vault.transitionPending || vault.requiresUnlock
    || typeof document === "undefined" || document.hidden) return null;
  return [state.generation, vault.securityEpoch];
}

export function ptyProgramOwner(state: State, agent: string, bindSubscription = true) {
  const authority = owner(state);
  if (!authority || !state.capabilities.includes("run.plan")) return null;
  const preset = readPtyPresets(state.ptyPresets).find((p) => "pty:" + p.id === agent);
  return preset ? JSON.stringify([authority, descriptor(preset), bindSubscription ? state.subscriptionId : null]) : null;
}

// Follow the SQL ownership constraints of pty_catalog::Approved::load.
// Only Core can check the private spec and executable binding.
export function ptyTaskOwner(state: State, taskId: string, selected = true) {
  const authority = owner(state);
  if (!authority || (selected && (state.page !== "feed" || state.selectedTaskId !== taskId))) return null;
  const tasks = state.tasks.filter((t) => t.id === taskId);
  const task = tasks[0];
  if (tasks.length !== 1 || !task || !ptyScopes(task.requestedScope) || task.parentTaskId != null
    || state.tasks.some((t) => t.id !== taskId && t.runId === task.runId)) return null;
  const runs = state.runs.filter((r) => r.id === task.runId);
  const run = runs[0];
  if (runs.length !== 1 || !run || run.state !== "active" || run.leadAgent !== task.agentId) return null;
  const preset = readPtyPresets(state.ptyPresets).find((p) => "pty:" + p.id === task.agentId);
  if (!preset) return null;
  if (task.planOnly) {
    if (!state.capabilities.includes("run.approve") || task.state !== "ready" || task.activeDispatchId || task.slotHeld) return null;
  } else if (!task.activeDispatchId || task.dispatchState !== "active" || task.state !== "running" || !task.slotHeld
    || state.tasks.some((t) => t.id !== taskId && t.activeDispatchId === task.activeDispatchId)) return null;
  return JSON.stringify([authority, descriptor(preset), run.id, run.createdAtMs, run.projectId, run.baseRef,
    run.policyVersion, run.objective, taskId, task.revision, task.createdAtMs, task.attemptCount, task.planOnly,
    task.activeDispatchId, task.requestedScope]);
}

// Observe loss synchronously, even when React batches the restoration.
// A routine list refresh may legitimately replace a nonempty subscription.
export function observePty(subscribe: Subscribe, check: () => void) {
  const offFleet = subscribe(check);
  const offVault = useVaultStore.subscribe(check);
  document.addEventListener("visibilitychange", check);
  return () => {
    offFleet();
    offVault();
    document.removeEventListener("visibilitychange", check);
  };
}

// Capture authority before IPC and keep observing it until the call
// resolves. An identical later projection cannot revive a lost request.
export async function withPtyOwner<T>(
  subscribe: Subscribe, read: () => string | null, work: () => Promise<T>,
) {
  const initial = read();
  if (!initial) return null;
  let invalid = false;
  const dispose = observePty(subscribe, () => { if (read() !== initial) invalid = true; });
  try {
    const result = await work();
    return !invalid && read() === initial ? result : null;
  } finally {
    dispose();
  }
}

export function ptyRequest<T extends { requestId?: string }>(
  subscribe: Subscribe, read: () => string | null, send: (requestId: string) => Promise<T>,
) {
  return withPtyOwner(subscribe, read, async () => {
    const requestId = "pty-review-" + crypto.randomUUID();
    const reply = await send(requestId);
    return reply?.requestId === requestId ? reply : null;
  });
}
