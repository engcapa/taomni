import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useOrchestrationStore as fleet } from "./orchestrationStore";
import { exitView } from "./ptyExitOwner";
import { useVaultStore as vault } from "./vaultStore";
import { useWorkspacePlatformStore as workspace } from "./workspacePlatformStore";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const session = (i: number) => "sub-" + i.toString(16).padStart(32, "0");
const workspaceId = workspace.getState().activeWorkspaceId;

function snap(i: number) {
  return {
    generation: "original", subscriptionId: session(i), windowLabel: "main", watermarkSeq: "2",
    runs: [{ id: "r", projectId: "p", state: "active" }], approvals: [], questions: [],
    tasks: [{
      runId: "r", id: "a", activeDispatchId: "d", agentId: "pty:aider", attemptCount: 2,
      revision: "8", createdAtMs: 11, updatedAtMs: 21, state: "failed", dispatchState: "fenced",
      slotHeld: false, retryBlocked: true, requestedScope: ["worktree:read", "pty.review"],
      failureReason: "PTY_REVIEW_INTERRUPTED", ptyInterruptedExit: {
        generation: "original", runId: "r", taskId: "a", dispatchId: "d", agentId: "pty:aider", attempt: 2,
        exitCode: 0, writtenCount: 2, bytes: 88, observedAtMs: 17, recoveredAtMs: 21, report: "accepted",
      },
    }],
    settings: { maxConcurrentSlots: 3, activeSlots: 0 },
  };
}

function refresh(response: unknown) {
  invoke.mockResolvedValueOnce(response);
  return fleet.getState().refresh();
}

function view() {
  const state = fleet.getState();
  expect(state.tasks.every((task) => !("ptyInterruptedExit" in task))).toBe(true);
  return exitView(state, state.tasks[0], state.generation);
}

beforeEach(async () => {
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockResolvedValue(true);
  await refresh(snap(0));
  expect(view()).toEqual(snap(0).tasks[0].ptyInterruptedExit);
});

afterEach(() => {
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  workspace.setState({ activeWorkspaceId: workspaceId });
});

it("keeps a real subscription rotation, strips missing owner labels and refuses ambiguous or stale attempts", async () => {
  const initial = snap(20);
  for (const fields of [
    { windowLabel: "detached" }, { windowLabel: undefined }, { subscriptionId: "unverified" },
  ]) {
    await refresh({ ...initial, ...fields });
    expect(view()).toBeNull();
  }
  const [task] = initial.tasks;
  let sequence = 50;
  for (const fields of [
    { tasks: [task, { ...task, id: "second" }] }, { tasks: [task, { ...task, activeDispatchId: "another" }] },
    { runs: initial.runs.concat(initial.runs) }, { runs: [{ ...initial.runs[0], state: "archived" }] },
    { tasks: [{ ...task, attemptCount: 3 }] },
    { tasks: [{ ...task, ptyInterruptedExit: { ...task.ptyInterruptedExit, generation: "foreign" } }] },
    { tasks: [{ ...task, ptyInterruptedExit: { ...task.ptyInterruptedExit, prompt: "private" } }] },
  ]) {
    await refresh({ ...initial, subscriptionId: session(++sequence), ...fields });
    expect(view()).toBe("refresh");
    expect(JSON.stringify(fleet.getState().tasks)).not.toContain("private");
  }
  await refresh(snap(21));
  expect(view()).toEqual(task.ptyInterruptedExit);
  await refresh(snap(21));
  expect(view()).toBe("refresh");
  await refresh(snap(22));
  expect(view()).toEqual(task.ptyInterruptedExit);
  await fleet.getState().dispose();
  expect(view()).toBeNull();
});

it("does not cache a late receipt or let a transient change replay the previous summary", async () => {
  const interrupts = [
    () => { vault.setState({ state: "locked" }); vault.setState({ state: "unlocked" }); },
    () => { vault.setState({ transitionPending: true }); vault.setState({ transitionPending: false }); },
    () => { vault.setState({ requiresUnlock: true }); vault.setState({ requiresUnlock: false }); },
    () => { vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }); },
    () => { workspace.setState({ activeWorkspaceId: "replaced" }); workspace.setState({ activeWorkspaceId: workspaceId }); },
    () => { fleet.setState({ page: "usage" }); fleet.setState({ page: "feed" }); },
    () => { fleet.setState({ windowLabel: "secondary" }); fleet.setState({ windowLabel: "main" }); },
    () => { fleet.setState({ generation: "changed" }); fleet.setState({ generation: "original" }); },
    () => {
      const old = fleet.getState().subscriptionId;
      fleet.setState({ subscriptionId: session(55) });
      fleet.setState({ subscriptionId: old });
    },
    () => {
      const tasks = fleet.getState().tasks;
      fleet.setState({ tasks: tasks.map((row) => ({ ...row, requestedScope: ["worktree:read"] })) });
      fleet.setState({ tasks });
    },
    () => {
      const tasks = fleet.getState().tasks;
      fleet.setState({ tasks: tasks.map((row) => ({ ...row, revision: "9" })) });
      fleet.setState({ tasks });
    },
  ];
  for (const [i, interrupt] of interrupts.entries()) {
    const old = fleet.getState().ptyExits;
    let finish!: (reply: unknown) => void;
    const pending = refresh(new Promise((resolve) => { finish = resolve; }));
    interrupt();
    expect(fleet.getState().ptyExits, "retained " + i).toBe("refresh");
    fleet.setState({ ptyExits: old });
    expect(fleet.getState().ptyExits, "replayed " + i).toBe("refresh");
    finish(snap(2 * i + 1));
    await pending;
    expect(view(), "late " + i).toBe("refresh");
    await refresh(snap(2 * i + 2));
    expect(view()).toEqual(snap(0).tasks[0].ptyInterruptedExit);
  }
});

it("requires a separate refresh after a locked read, and ignores out-of-order completions", async () => {
  vault.setState({ state: "locked" });
  await refresh(snap(1));
  vault.setState({ state: "unlocked" });
  expect(view()).toBe("refresh");
  let finish!: (reply: unknown) => void;
  const stale = refresh(new Promise((resolve) => { finish = resolve; }));
  const current = snap(3);
  current.tasks[0].ptyInterruptedExit.report = "pending";
  await refresh(current);
  finish(snap(2));
  await stale;
  expect(view()).toEqual(current.tasks[0].ptyInterruptedExit);
});
