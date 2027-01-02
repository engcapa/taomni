import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { RaceArtifactRecord } from "../lib/orchestration/raceArtifact";
import { useOrchestrationStore as fleet } from "./orchestrationStore";
import { useVaultStore as vault } from "./vaultStore";
import { useWorkspacePlatformStore as workspace } from "./workspacePlatformStore";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const current = () => fleet.getState().raceArtifacts;
const subscription = (n: number) => "sub-" + n.toString(16).padStart(32, "0");

function snapshot(n: number, status: RaceArtifactRecord["status"] = "complete") {
  return {
    generation: "g", windowLabel: "main", subscriptionId: subscription(n), watermarkSeq: "9",
    capabilities: ["run.tools", "race.select"], approvals: [], questions: [],
    runs: [{ id: "r", projectId: "p", state: "active" }],
    tasks: [{
      id: "a", runId: "r", agentId: "Codex", revision: "2", createdAtMs: 1, updatedAtMs: 7,
      state: "completed", attemptCount: 1, openRaceId: null, planOnly: false,
      requestedScope: ["worktree:read", "worktree:write"],
      raceSelection: { raceId: "race-1", dispatchId: "d", eventSeq: "8", selectedAtMs: 8,
        contestantCount: 2, preservedLosingWorktreeCount: 1 },
      raceArtifact: { generation: "g", runId: "r", taskId: "a", raceId: "race-1", dispatchId: "d", eventSeq: "8", status },
    }],
    settings: { maxConcurrentSlots: 2, activeSlots: 0 },
  };
}

function refresh(response: unknown) {
  invoke.mockResolvedValueOnce(response);
  return fleet.getState().refresh();
}

beforeEach(async () => {
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockResolvedValue(true);
  await refresh(snapshot(1));
  expect(current()?.winners.get("a")?.status).toBe("complete");
  expect(fleet.getState().tasks[0]).not.toHaveProperty("raceArtifact");
});

afterEach(() => {
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
});

it("replaces evidence on ordinary refresh and strips it on an older main snapshot or capability loss", async () => {
  for (const [i, status] of (["partial", "conflict", "missing", "complete"] as const).entries()) {
    await refresh(snapshot(i + 2, status));
    expect(current()?.winners.get("a")?.status).toBe(status);
    expect(current()?.subscriptionId).toBe(subscription(i + 2));
  }
  for (const fields of [{ windowLabel: undefined }, { windowLabel: "child" }, { capabilities: ["race.select"] },
    { capabilities: ["run.tools"] }, { generation: "another" }]) {
    await refresh({ ...snapshot(8), ...fields });
    expect(current()).toBeNull();
    expect(fleet.getState().tasks[0]).not.toHaveProperty("raceArtifact");
    await refresh(snapshot(9));
    expect(current()?.winners.get("a")?.status).toBe("complete");
  }
  const prior = snapshot(10);
  await refresh({ ...prior, tasks: prior.tasks.map(({ raceArtifact: _, ...rest }) => rest) });
  expect(current()).toBeNull();
  expect(fleet.getState().tasks[0].raceSelection?.dispatchId).toBe("d");
});

it("clears before a page, workspace, account, task or session can be restored and refuses late reads", async () => {
  const primary = workspace.getState().activeWorkspaceId;
  const interruption = [
    () => { fleet.setState({ page: "usage" }); fleet.setState({ page: "feed" }); },
    () => { fleet.setState({ settingsOpen: true }); fleet.setState({ settingsOpen: false }); },
    () => { fleet.setState({ newRunOpen: true }); fleet.setState({ newRunOpen: false }); },
    () => { workspace.setState({ activeWorkspaceId: "different" }); workspace.setState({ activeWorkspaceId: primary }); },
    () => { vault.setState({ state: "locked" }); vault.setState({ state: "unlocked" }); },
    () => { vault.setState({ requiresUnlock: true }); vault.setState({ requiresUnlock: false }); },
    () => { vault.setState({ transitionPending: true }); vault.setState({ transitionPending: false }); },
    () => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }),
    () => { fleet.setState({ windowLabel: "child" }); fleet.setState({ windowLabel: "main" }); },
    () => { fleet.setState({ capabilities: [] }); fleet.setState({ capabilities: ["race.select", "run.tools"] }); },
    () => { fleet.setState({ connected: false }); fleet.setState({ connected: true }); },
    () => { fleet.setState({ generation: "other" }); fleet.setState({ generation: "g" }); },
    () => {
      const { subscriptionId } = fleet.getState();
      fleet.setState({ subscriptionId: subscription(42) });
      fleet.setState({ subscriptionId });
    },
    () => {
      const { tasks } = fleet.getState();
      fleet.setState({ tasks: tasks.map((task) => ({ ...task, revision: "5" })) });
      fleet.setState({ tasks });
    },
  ];
  for (const [i, interrupt] of interruption.entries()) {
    const old = current();
    let resolve!: (response: unknown) => void;
    const pending = refresh(new Promise((finish) => { resolve = finish; }));
    interrupt();
    expect(current(), "retained row " + i).toBeNull();
    fleet.setState({ raceArtifacts: old });
    expect(current(), "replayed row " + i).toBeNull();
    resolve(snapshot(2 + 2 * i));
    await pending;
    expect(current(), "late row " + i).toBeNull();
    expect(fleet.getState().tasks[0].raceSelection?.eventSeq).toBe("8");
    await refresh(snapshot(3 + 2 * i, "partial"));
    expect(current()?.winners.get("a")?.status).toBe("partial");
  }
});

it("does not retain comparison capability from a detached or implicit main window", async () => {
  const capabilities = ["run.tools", "race.select", "race.compareArtifact", "race.reviewBranch", "race.inspectFiles", "race.previewCommit", "race.saveCommit"];
  for (const windowLabel of [undefined, "tools"]) {
    await refresh({ ...snapshot(21), capabilities, windowLabel });
    expect(fleet.getState().capabilities).not.toContain("race.compareArtifact");
    expect(fleet.getState().capabilities).not.toContain("race.reviewBranch");
    expect(fleet.getState().capabilities).not.toContain("race.inspectFiles");
    expect(fleet.getState().capabilities).not.toContain("race.previewCommit");
    expect(fleet.getState().capabilities).not.toContain("race.saveCommit");
    expect(current()).toBeNull();
  }
  await refresh({ ...snapshot(22), capabilities });
  expect(fleet.getState().capabilities).toContain("race.compareArtifact");
  expect(fleet.getState().capabilities).toContain("race.saveCommit");
  expect(current()?.winners.get("a")?.status).toBe("complete");
});
