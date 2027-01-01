import { afterEach, beforeEach, expect, it } from "vitest";
import { useOrchestrationStore as fleet, type OrchestrationUiState } from "./orchestrationStore";
import { useVaultStore as vault } from "./vaultStore";
import { refreshRemote, remotePlanOwner, remoteTaskOwner } from "./remoteSessionOwner";
import { sshTreeAction } from "../lib/orchestration/databaseSession";

const peer = { name: "Example", version: "1", peerRef: "a".repeat(64) };
const other = { ...peer, peerRef: "b".repeat(64) };
const agent = "acp-v2";
const current = () => remotePlanOwner(fleet.getState(), agent, sshTreeAction);

beforeEach(() => {
  vault.setState({ state: "unlocked", transitionPending: false, requiresUnlock: false });
  const task: OrchestrationUiState["tasks"][number] = {
    id: "T", runId: "R", title: "Check tree", branch: "task/t", agentId: agent, dependsOn: [],
    requestedScope: ["worktree:read", sshTreeAction], planOnly: true, state: "ready", revision: "1",
    attemptCount: 0, retryFailureStreak: 0, createdAtMs: 123, updatedAtMs: 123, uiKind: "work", summary: "Check tree",
  };
  fleet.setState({
    ...fleet.getInitialState(), connected: true, subscriptionId: "A", generation: "g",
    capabilities: ["run.plan", "run.approve", "ssh.tree"], acpV2Peer: peer,
    selectedTaskId: task.id, page: "feed", tasks: [task],
    runs: [{ id: task.runId, projectId: "example", leadAgent: agent, baseRef: "main", policyVersion: "v1",
      objective: task.title, state: "active", createdAtMs: 123 }],
  }, true);
});
afterEach(() => {
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
});

it("binds the SSH draft and grant to the chosen ACP peer only", () => {
  const initial = current();
  const task = remoteTaskOwner(fleet.getState(), "T");
  expect(initial).toBeTruthy();
  expect(task).toBeTruthy();
  const otherAgent = () => remotePlanOwner(fleet.getState(), "Codex", sshTreeAction);
  const unaffected = otherAgent();
  fleet.setState({ acpV2Peer: other });
  expect(current()).not.toBe(initial);
  expect(remoteTaskOwner(fleet.getState(), "T")).not.toBe(task);
  expect(otherAgent()).toBe(unaffected);
  for (const acpV2Peer of [null, { ...peer, peerRef: "" }, { ...peer, isolation: "linux-bwrap-text-v1" as const }]) {
    fleet.setState({ acpV2Peer });
    expect(current()).toBeNull();
    expect(remoteTaskOwner(fleet.getState(), "T")).toBeNull();
  }
});

it("cannot rebind a tree plan when the configured peer is briefly replaced while refreshing", async () => {
  fleet.setState({ refresh: async () => {
    fleet.setState({ loading: true });
    fleet.setState({ acpV2Peer: other });
    fleet.setState({ acpV2Peer: peer });
    fleet.setState({ loading: false, subscriptionId: "B" });
  } });
  expect(await refreshRemote(fleet.subscribe, fleet.getState, agent, sshTreeAction)).toBeFalsy();
});
