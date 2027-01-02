import type { StoreApi } from "zustand";
import type { OrchestrationSubscriptionSnapshot as Snapshot, OrchestrationTask as Task } from "../lib/orchestration/ipc";
import { interruptedExit, interruptedTarget, type PtyInterruptedExit } from "../lib/orchestration/ptyInterruptedExit";
import type { OrchestrationUiState as State } from "./orchestrationStore";
import { useVaultStore as vault } from "./vaultStore";
import { useWorkspacePlatformStore as workspace } from "./workspacePlatformStore";

// A withdrawal leaves only a generic task-list refresh on the main window.
// Neither a private count nor a reference to a previous task is needed.
interface History {
  generation: string;
  subscription: string;
  records: ReadonlyMap<string, PtyInterruptedExit>;
}
export type PtyExitHistory = History | "refresh" | null;

export function withoutPtyExit(task: Task): Task {
  if (!("ptyInterruptedExit" in task)) return task;
  const { ptyInterruptedExit: _, ...ordinary } = task;
  return ordinary;
}

function unlocked() {
  const owner = vault.getState();
  return owner.state === "unlocked" && !owner.requiresUnlock && !owner.transitionPending;
}

function feed(state: State) {
  return state.page === "feed" && !state.settingsOpen && !state.newRunOpen;
}

function distinct(ids: (string | null | undefined)[]) {
  const unique = new Map<string, boolean>();
  for (const id of ids) if (id) unique.set(id, !unique.has(id));
  return unique;
}

function read(snap: Snapshot): History {
  const runs = distinct(snap.runs.map((run) => run.id));
  const tasks = distinct(snap.tasks.map((task) => task.id));
  const attempts = distinct(snap.tasks.map((task) => task.activeDispatchId));
  const records = new Map<string, PtyInterruptedExit>();
  for (const run of snap.runs) {
    if (!run.projectId || (run.state !== "active" && run.state !== "settled")) runs.delete(run.id);
  }
  for (const task of snap.tasks) {
    if (!runs.get(task.runId) || !tasks.get(task.id) || !task.activeDispatchId || !attempts.get(task.activeDispatchId)) continue;
    const receipt = interruptedExit(task, snap.generation);
    if (receipt) records.set(task.id, { ...receipt });
  }
  return { subscription: snap.subscriptionId, generation: snap.generation, records };
}

// A locally viewed review may replace the task object without changing
// its attempt. Do not let returning to a replaced attempt revive a receipt.
function sameAttempts(next: Task[], prior: Task[]) {
  return next === prior || (next.length === prior.length && next.every((task, i) => {
    const old = prior[i];
    if (task === old) return true;
    if (task.id !== old.id || task.runId !== old.runId || task.activeDispatchId !== old.activeDispatchId) return false;
    if (!interruptedTarget(old) && !interruptedTarget(task)) return true;
    return interruptedTarget(old) && interruptedTarget(task) && task.agentId === old.agentId
      && task.attemptCount === old.attemptCount && task.revision === old.revision
      && task.updatedAtMs === old.updatedAtMs && task.createdAtMs === old.createdAtMs;
  }));
}

export function exitView(state: State, task: Task, generation: string): PtyInterruptedExit | "refresh" | null {
  const current = state.ptyExits;
  if (!current || !unlocked() || !feed(state) || !state.connected || state.error || state.windowLabel !== "main"
    || !state.subscriptionId || state.generation !== generation || state.selectedTaskId !== task.id
    || !interruptedTarget(task) || !state.tasks.includes(task)) return null;
  if (state.loading || current === "refresh") return "refresh";
  if (current.subscription !== state.subscriptionId || current.generation !== generation) return null;
  const receipt = current.records.get(task.id);
  return (receipt && interruptedExit(task, generation, receipt)) || "refresh";
}

export function watchPtyExits(store: StoreApi<State>) {
  let revision = 0;
  const fresh = new WeakMap<History, number>();
  function clear() {
    revision++;
    const current = store.getState().ptyExits;
    if (current && current !== "refresh") store.setState({ ptyExits: "refresh" });
  }
  const offVault = vault.subscribe((next, prior) => {
    if (next.securityEpoch !== prior.securityEpoch || next.state !== prior.state ||
      next.transitionPending !== prior.transitionPending || next.requiresUnlock !== prior.requiresUnlock) clear();
  });
  const offWorkspace = workspace.subscribe((next, prior) => {
    if (next.activeWorkspaceId !== prior.activeWorkspaceId) clear();
  });
  const offStore = store.subscribe((next, prior) => {
    const changed = next.connected !== prior.connected || next.windowLabel !== prior.windowLabel ||
      next.subscriptionId !== prior.subscriptionId || next.generation !== prior.generation || feed(next) !== feed(prior) ||
      next.runs !== prior.runs || !sameAttempts(next.tasks, prior.tasks);
    const index = next.ptyExits;
    const before = revision;
    if (changed) revision++;
    if (!index || index === "refresh") return;
    const replaced = index !== prior.ptyExits;
    const published = replaced && fresh.get(index) === before;
    if (replaced) fresh.delete(index);
    if (!unlocked() || !feed(next) || !next.connected || next.error || next.windowLabel !== "main" ||
      index.subscription !== next.subscriptionId || index.generation !== next.generation ||
      (!published && (changed || replaced))) clear();
  });
  if (typeof document !== "undefined") document.addEventListener("visibilitychange", clear);
  return {
    begin() {
      const { subscriptionId } = store.getState();
      const started = unlocked() && feed(store.getState()) ? revision : null;
      return (snap: Snapshot): PtyExitHistory => {
        if (snap.windowLabel !== "main" || !snap.generation || typeof snap.subscriptionId !== "string" ||
          !/^sub-[a-f0-9]{32}$/.test(snap.subscriptionId) || !snap.tasks.some(interruptedTarget)) return null;
        if (snap.subscriptionId === subscriptionId || started !== revision || !unlocked() || !feed(store.getState()) ||
          (typeof document !== "undefined" && document.hidden)) return "refresh";
        const index = read(snap);
        fresh.set(index, revision);
        return index;
      };
    },
    dispose() {
      offStore();
      offVault();
      offWorkspace();
      if (typeof document !== "undefined") document.removeEventListener("visibilitychange", clear);
    },
  };
}
