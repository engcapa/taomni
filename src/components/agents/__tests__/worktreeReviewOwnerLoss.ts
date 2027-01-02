import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";

export const interruptions = [
  ["Settings", () => {
    fleet.setState({ settingsOpen: true });
    fleet.setState({ settingsOpen: false });
  }],
  ["New Run", () => {
    fleet.setState({ newRunOpen: true });
    fleet.setState({ newRunOpen: false });
  }],
  ["Usage page", () => {
    fleet.setState({ page: "usage" });
    fleet.setState({ page: "feed" });
  }],
  ["hidden document", () => {
    const original = Object.getOwnPropertyDescriptor(document, "hidden");
    Object.defineProperty(document, "hidden", { configurable: true, value: true });
    document.dispatchEvent(new Event("visibilitychange"));
    if (original) Object.defineProperty(document, "hidden", original);
    else Reflect.deleteProperty(document, "hidden");
    document.dispatchEvent(new Event("visibilitychange"));
  }],
  ["Vault transition", () => {
    vault.setState({ transitionPending: true });
    vault.setState({ transitionPending: false });
  }],
  ["transport error", () => {
    const error = fleet.getState().error;
    fleet.setState({ error: "Temporary transport error" });
    fleet.setState({ error });
  }],
  ["duplicate dispatch", () => {
    const tasks = fleet.getState().tasks;
    const selected = tasks.find((task) => task.id === fleet.getState().selectedTaskId)!;
    fleet.setState({ tasks: tasks.map((task) => task.id === "T-142" ? {
      ...task, activeDispatchId: selected.activeDispatchId,
    } : task) });
    fleet.setState({ tasks });
  }],
  ["missing run", () => {
    const runs = fleet.getState().runs;
    const selected = fleet.getState().tasks.find((task) => task.id === fleet.getState().selectedTaskId)!;
    fleet.setState({ runs: runs.filter((run) => run.id !== selected.runId) });
    fleet.setState({ runs });
  }],
  ["replacement subscription", () => {
    const subscriptionId = fleet.getState().subscriptionId;
    fleet.setState({ subscriptionId: "temporary-other-subscription" });
    fleet.setState({ subscriptionId });
  }],
] as const;
