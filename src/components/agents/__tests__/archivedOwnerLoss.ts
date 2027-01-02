import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";

export const archivedOwnerLosses = ["error", "settingsOpen", "newRunOpen"] as const;
export type ArchivedOwnerLoss = typeof archivedOwnerLosses[number];

// Exercise a loss and recovery in the same React batch. Changing only
// the final state cannot retire an older approved review.
export function transientArchivedOwnerLoss(field: ArchivedOwnerLoss) {
  const original = fleet.getState();
  if (field === "error") {
    fleet.setState({ error: "Unavailable" });
    fleet.setState({ error: original.error });
  } else {
    fleet.setState({ [field]: true });
    fleet.setState({ [field]: original[field] });
  }
}
