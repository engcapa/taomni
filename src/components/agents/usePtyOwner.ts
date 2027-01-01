import { ptyProgramOwner, ptyTaskOwner } from "../../stores/ptyOwner";
import { useObservedOwner } from "./useObservedOwner";

export function usePtyOwner(target: string | undefined, mode: "task" | "program") {
  return useObservedOwner(target, mode === "task" ? ptyTaskOwner : ptyProgramOwner);
}
