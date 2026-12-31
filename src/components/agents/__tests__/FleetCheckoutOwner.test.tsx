import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetWorktreeRecovery } from "../FleetWorktreeRecovery";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const url = location.href;
const fixture = "/?fleetFixture=archived-run&artifacts=1&cleanup=1&retained=1&retainedTree=1&retainedIndex=1&stageRecovery=1";
const runId = "run-billing-1";
const generation = "browser-stub-gen-1";
const operations = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_artifact_retirement")
  .map(([, args]) => args.request.command.operation);
let hidden = false;
beforeEach(async () => {
  hidden = false;
  vi.spyOn(document, "hidden", "get").mockImplementation(() => hidden);
  window.history.replaceState({}, "", fixture);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  await fleet.getState().refresh();
  fleet.setState({ selectedTaskId: "T-143" });
  render(<FleetWorktreeRecovery runId={runId} generation={generation} epoch={0} />);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", url);
});

function revoke(reason: string, grant: string) {
  const { capabilities, subscriptionId, runs, tasks } = fleet.getState();
  if (reason === "grant") fleet.setState({ capabilities: capabilities.filter((item) => item !== grant) });
  if (reason === "replacement") fleet.setState({ runs: runs.map((row) => ({ ...row, createdAtMs: row.createdAtMs + 1 })) });
  if (reason === "vault") { vault.setState({ transitionPending: true }); vault.setState({ transitionPending: false }); }
  if (reason === "refresh") { fleet.setState({ loading: true }); fleet.setState({ loading: false }); }
  if (reason === "subscription") fleet.setState({ subscriptionId: "sub-replaced" });
  if (reason === "selection") fleet.setState({ selectedTaskId: "T-142" });
  if (reason === "hidden") {
    hidden = true;
    document.dispatchEvent(new Event("visibilitychange"));
    hidden = false;
    document.dispatchEvent(new Event("visibilitychange"));
  }
  fleet.setState({ capabilities, subscriptionId, runs, tasks, selectedTaskId: "T-143" });
}

for (const [name, grant, action] of [
  ["checkout", "worktree.recovery", "apply"],
  ["staging", "worktree.retainedIndex", "compare"],
  ["stage-copy", "worktree.stageRecovery", "save"],
]) {
  const id = (key: string) => screen.getByTestId("fleet-" + name + "-" + key);
  const click = (key: string) => act(async () => { id(key).click(); });
  const issued = () => operations().filter((op) => op.type === action || op.action?.type === action);
  async function ready() {
    await click("open");
    fireEvent.change(id("choice"), { target: { value: name === "checkout" ? "wt-d-01" : "wt-d-05" } });
    await click("inspect");
    if (name === "stage-copy") {
      await click("read");
      await click("review");
      await click("public");
      await click("private");
    } else await click(name === "staging" ? "consent" : "confirm");
    expect(id(action)).toBeEnabled();
    expect(issued()).toHaveLength(0);
  }
  it.each(["grant", "subscription", "selection", "vault", "hidden", "replacement", "refresh"])(
    "drops the " + name + " decision after same-turn %s loss", async (reason) => {
      await ready();
      const submit = id(action);
      await act(async () => { revoke(reason, grant); submit.click(); });
      expect(issued()).toHaveLength(0);
      expect(screen.queryByTestId("fleet-" + name + "-modal")).toBeNull();
      expect(screen.queryByTestId("fleet-" + name + "-" + action)).toBeNull();
      expect(id("open")).toBeEnabled();
    },
  );
  it("leaves the " + name + " decision intact when unrelated capabilities change", async () => {
    await ready();
    act(() => fleet.setState({ capabilities: [...fleet.getState().capabilities, "other"].reverse() }));
    expect(id(action)).toBeEnabled();
    expect(issued()).toHaveLength(0);
  });
}
