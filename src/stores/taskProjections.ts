import type { StoreApi } from "zustand";
import type { OrchestrationTask as Task } from "../lib/orchestration/ipc";
import { withoutRaceArtifact } from "../lib/orchestration/raceArtifact";
import { withoutTaskFlow } from "../lib/orchestration/taskFlow";
import { withoutFeedLinks } from "../lib/orchestration/feedLinks";
import type { OrchestrationUiState as State } from "./orchestrationStore";
import { watchResidentSnapshots } from "./residentSnapshot";
import { watchFeedLinks } from "./feedLinkOwner";
import { watchTaskFlows } from "./taskFlowOwner";
import { watchRaceArtifacts } from "./raceArtifactOwner";
import { watchPtyExits, withoutPtyExit } from "./ptyExitOwner";
import { watchHandoffSettlements } from "./handoffSettlementOwner";

// Never copy private projections into a task, even for malformed or legacy snapshots.
export function ordinaryTask(task: Task): Task {
  const clean = withoutPtyExit(withoutRaceArtifact(withoutFeedLinks(withoutTaskFlow(task))));
  if (!("handoffSettlement" in clean)) return clean;
  const { handoffSettlement: _, ...ordinary } = clean;
  return ordinary;
}

export function watchTaskProjections(store: StoreApi<State>) {
  const resident = watchResidentSnapshots(store);
  const links = watchFeedLinks(store);
  const flows = watchTaskFlows(store);
  const artifacts = watchRaceArtifacts(store);
  const exits = watchPtyExits(store);
  const handoffs = watchHandoffSettlements(store);
  return {
    begin() {
      return {
        residentTasks: resident.begin(),
        readLinks: links.begin(),
        readFlows: flows.begin(),
        readRaceArtifacts: artifacts.begin(),
        readPtyExits: exits.begin(),
        readHandoffs: handoffs.begin(),
      };
    },
    dispose() {
      resident.dispose();
      links.dispose();
      flows.dispose();
      artifacts.dispose();
      exits.dispose();
      handoffs.dispose();
    },
  };
}
