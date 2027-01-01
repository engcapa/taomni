import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useOrchestrationStore as fleet } from "./orchestrationStore";
import { useVaultStore as vault } from "./vaultStore";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const fields = ["acpResident", "codexResident", "claudeResident"] as const;

function snapshot(subscriptionId: string, generation = "profile", windowLabel = "main") {
  const tasks = fields.map((field, index) => {
    const id = "task-" + index;
    const activeDispatchId = "worker-" + index;
    return {
      id, runId: "run", activeDispatchId, attemptCount: 1,
      agentId: ["Gemini", "Codex", "Claude Code"][index], state: "running", slotHeld: true,
      dispatchState: "active", summary: subscriptionId, progressNote: "retained",
      [field]: {
        generation, runId: "run", taskId: id, dispatchId: activeDispatchId, attempt: 1,
        waiting: 0, recorded: 0, written: 1, recovered: 1, uncertain: 0, blocked: 0,
      },
    };
  });
  return {
    generation, windowLabel, subscriptionId, tasks, watermarkSeq: "9", runs: [], approvals: [], questions: [],
    settings: { maxConcurrentSlots: 4, activeSlots: 3 },
  };
}

function check(subscriptionId: string, allowed: boolean) {
  const { tasks } = fleet.getState();
  expect(tasks).toHaveLength(fields.length);
  fields.forEach((field, i) => {
    expect(tasks[i].progressNote).toBe("retained");
    expect(tasks[i].summary).toBe(subscriptionId);
    expect(Object.hasOwn(tasks[i], field)).toBe(allowed);
    if (allowed) expect(tasks[i][field]?.recovered).toBe(1);
  });
}

function refresh(response: unknown) {
  invoke.mockResolvedValueOnce(response);
  return fleet.getState().refresh();
}

function pending() {
  let finish!: (value: unknown) => void;
  const done = refresh(new Promise((resolve) => { finish = resolve; }));
  return { finish, done };
}

beforeEach(async () => {
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockResolvedValue(true);
  await refresh(snapshot("sub"));
  check("sub", true);
});

afterEach(() => {
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
});

it.each(["disconnect", "generation", "subscription", "window", "unlock", "transition", "epoch", "empty", "lock"])(
  "forgets published counts and rejects late counts across a transient %s change", async (reason) => {
    const request = pending();
    if (reason === "disconnect") fleet.setState({ connected: false });
    if (reason === "generation") fleet.setState({ generation: "restored" });
    if (reason === "subscription") fleet.setState({ subscriptionId: "other" });
    if (reason === "window") fleet.setState({ windowLabel: "detached" });
    if (reason === "unlock") vault.setState({ requiresUnlock: true });
    if (reason === "transition") vault.setState({ transitionPending: true });
    if (reason === "epoch") vault.setState({ securityEpoch: 1 });
    if (reason === "empty") vault.setState({ state: "empty" });
    if (reason === "lock") vault.setState({ state: "locked" });
    check("sub", false);
    fleet.setState({ connected: true, generation: "profile", subscriptionId: "sub", windowLabel: "main" });
    vault.setState({ requiresUnlock: false, transitionPending: false, state: "unlocked", securityEpoch: 0 });
    check("sub", false);
    request.finish(snapshot("late"));
    await request.done;
    check("late", false);
    await refresh(snapshot("verified"));
    check("verified", true);
    expect(invoke.mock.calls.every(([cmd]) =>
      cmd === "orchestration_subscribe" || cmd === "orchestration_unsubscribe")).toBe(true);
  },
);

it("keeps fresh main-window evidence on ordinary subscription rotation and profile replacement", async () => {
  const original = snapshot("next");
  await refresh(original);
  check("next", true);
  await refresh(snapshot("fresh", "other"));
  check("fresh", true);
  expect(fleet.getState().tasks[0].acpResident?.generation).toBe("other");
  await refresh(snapshot("detached", "other", "detached"));
  check("detached", false);
  expect(original.tasks[0].acpResident).toBeDefined();
});

it("cannot receive resident counts from a request started while the Vault was locked", async () => {
  vault.setState({ state: "locked" });
  const request = pending();
  vault.setState({ state: "unlocked" });
  request.finish(snapshot("late"));
  await request.done;
  check("late", false);
});

it("drops a released subscription's counts synchronously and ignores a late completion", async () => {
  const request = pending();
  const disposed = fleet.getState().dispose();
  check("sub", false);
  request.finish(snapshot("late"));
  await Promise.all([request.done, disposed]);
  check("sub", false);
  expect(fleet.getState().subscriptionId).toBeNull();
  expect(invoke).toHaveBeenCalledWith("orchestration_unsubscribe", { subscriptionId: "sub" });
  expect(invoke).toHaveBeenCalledWith("orchestration_unsubscribe", { subscriptionId: "late" });
});

it("keeps newer evidence on out-of-order completion and clears only counts on a failed refresh", async () => {
  const older = pending();
  await refresh(snapshot("newer"));
  older.finish(snapshot("stale"));
  await older.done;
  check("newer", true);
  invoke.mockRejectedValueOnce(new Error("offline"));
  await fleet.getState().refresh();
  check("newer", false);
  expect(fleet.getState().connected).toBe(false);
});
