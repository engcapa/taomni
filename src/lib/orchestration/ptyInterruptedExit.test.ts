import { expect, it } from "vitest";
import type { OrchestrationTask } from "./ipc";
import { interruptedExit, interruptedTarget, type PtyInterruptedExit } from "./ptyInterruptedExit";

const mark: PtyInterruptedExit = {
  generation: "profile", agentId: "pty:aider", taskId: "t", runId: "r", dispatchId: "d", attempt: 1,
  observedAtMs: 50, recoveredAtMs: 70, exitCode: 0, bytes: 0, writtenCount: 1, report: "accepted",
};
const task: OrchestrationTask = {
  agentId: mark.agentId, id: "t", runId: "r", activeDispatchId: "d", attemptCount: 1,
  createdAtMs: 25, updatedAtMs: 70, branch: "main", revision: "5", retryFailureStreak: 0, title: "read",
  state: "failed", failureReason: "PTY_REVIEW_INTERRUPTED", slotHeld: false, dispatchState: "fenced",
  retryBlocked: true, requestedScope: ["worktree:read", "pty.review"], ptyInterruptedExit: mark,
};

it("binds each interrupted report to the exact current fenced attempt and slot", () => {
  expect(interruptedExit(task, "profile")).toEqual(mark);
  expect(interruptedExit(task, "other")).toBeNull();
  const mismatches: Partial<OrchestrationTask>[] = [
    { agentId: "pty:amp" }, { state: "running" }, { state: "completed" }, { planOnly: true },
    { dispatchState: "active" }, { slotHeld: true }, { slotHeld: undefined }, { operationId: "unknown" },
    { failureReason: "EXIT_UNVERIFIED" }, { attemptCount: 2 }, { activeDispatchId: null },
    { updatedAtMs: 71 }, { createdAtMs: 60 }, { runId: "other" }, { id: "other" }, { activeDispatchId: "other" },
    { retryBlocked: false }, { requestedScope: ["pty.review"] }, { requestedScope: ["pty.review", "worktree:write"] },
    { requestedScope: ["pty.review", "worktree:read", "another"] }, { acpRecovery: "reconnecting" },
    { acpInterruption: "requested" }, { ptyInterruptedExit: undefined },
  ];
  for (const change of mismatches) expect(interruptedExit({ ...task, ...change }, "profile")).toBeNull();
  for (const agentId of ["Claude Code", "Codex", "aider", "pty:", "pty:aider/example"]) {
    expect(interruptedExit({ ...task, agentId, ptyInterruptedExit: { ...mark, agentId } }, "profile")).toBeNull();
  }
});

it("identifies the interrupted task without claiming an exit until the private summary is checked", () => {
  const ordinary = { ...task, ptyInterruptedExit: undefined };
  expect(interruptedTarget(ordinary)).toBe(true);
  expect(interruptedExit(ordinary, "profile")).toBeNull();
  expect(interruptedExit(ordinary, "profile", mark)).toEqual(mark);
  for (const changed of [
    { id: " " }, { runId: "" }, { attemptCount: 0 }, { activeDispatchId: null },
    { retryBlocked: false }, { acpRecovery: "reconnecting" as const }, { slotHeld: true },
    { failureReason: "EXIT_UNVERIFIED" }, { requestedScope: ["worktree:read"] },
  ]) expect(interruptedTarget({ ...ordinary, ...changed })).toBe(false);
});

it("keeps a confirmed report separate from a zero exit with no confirmation", () => {
  for (const change of [
    { exitCode: 9 }, { writtenCount: 0 }, { bytes: -1 }, { writtenCount: 9 }, { bytes: 16 * 1024 * 1024 + 1 },
    { observedAtMs: 71 }, { observedAtMs: 0 }, { observedAtMs: NaN }, { exitCode: 0.2 },
    { pid: 100 }, { raw: "hidden" }, { prompt: "never" }, { replay: true },
  ]) expect(interruptedExit({ ...task, ptyInterruptedExit: { ...mark, ...change } }, "profile")).toBeNull();
  for (const report of ["pending", "failed"] as const) {
    for (const exitCode of [0, 9, 255]) {
      const value = { ...mark, report, exitCode, writtenCount: 0 };
      expect(interruptedExit({ ...task, ptyInterruptedExit: value }, "profile")).toEqual(value);
    }
  }
  for (const bad of [-1, 256, Infinity, NaN, 0.1]) {
    const value = { ...mark, report: "failed" as const, exitCode: bad };
    expect(interruptedExit({ ...task, ptyInterruptedExit: value }, "profile")).toBeNull();
  }
});
