import { vi } from "vitest";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";

export const workspaceLosses = ["subscription", "vault", "slot", "dispatch", "duplicateDispatch", "capability", "selection",
  "error", "loading", "settingsOpen", "newRunOpen", "page", "visibility"] as const;
export type WorkspaceLoss = typeof workspaceLosses[number];

// Losing the owner and restoring the same state in a single React batch
// must not authorize a previously reviewed command.
export function interruptWorkspaceOwner(reason: WorkspaceLoss, taskId: string, action: string) {
  const state = fleet.getState();
  const task = state.tasks.find((row) => row.id === taskId)!;
  const other = taskId === "T-141" ? "T-142" : "T-141";
  if (reason === "subscription") {
    fleet.setState({ subscriptionId: "temporary" });
    fleet.setState({ subscriptionId: state.subscriptionId });
  } else if (reason === "vault") {
    const previous = vault.getState().transitionPending;
    vault.setState({ transitionPending: true });
    vault.setState({ transitionPending: previous });
  } else if (reason === "slot" || reason === "dispatch" || reason === "duplicateDispatch") {
    fleet.setState({ tasks: state.tasks.map((row) => reason === "duplicateDispatch" && row.id === other
      ? { ...row, activeDispatchId: task.activeDispatchId } : row.id === taskId && reason !== "duplicateDispatch"
        ? { ...row, ...(reason === "slot" ? { slotHeld: false } : { activeDispatchId: "temporary" }) } : row) });
    fleet.setState({ tasks: state.tasks });
  } else if (reason === "capability") {
    fleet.setState({ capabilities: state.capabilities.filter((value) => value !== action) });
    fleet.setState({ capabilities: state.capabilities });
  } else if (reason === "selection") {
    fleet.setState({ selectedTaskId: other });
    fleet.setState({ selectedTaskId: state.selectedTaskId });
  } else if (reason === "error") {
    fleet.setState({ error: "Unavailable" });
    fleet.setState({ error: state.error });
  } else if (reason === "page") {
    fleet.setState({ page: "usage" });
    fleet.setState({ page: state.page });
  } else if (reason === "visibility") {
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    document.dispatchEvent(new Event("visibilitychange"));
    hidden.mockRestore();
    document.dispatchEvent(new Event("visibilitychange"));
  } else {
    fleet.setState({ [reason]: true });
    fleet.setState({ [reason]: state[reason] });
  }
}
