import { useLayoutEffect, useReducer, useRef } from "react";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { observePty, ptyProgramOwner, ptyTaskOwner } from "../../stores/ptyOwner";

export function usePtyOwner(target: string | undefined, mode: "task" | "program") {
  const serial = useRef(0);
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  const read = () => !target ? null : mode === "task"
    ? ptyTaskOwner(fleet.getState(), target) : ptyProgramOwner(fleet.getState(), target);
  const projection = read();
  const revision = serial.current;
  useLayoutEffect(() => {
    if (!target) return;
    let previous = projection;
    function changed() {
      const next = read();
      if (next === previous) return;
      previous = next;
      serial.current++;
      redraw();
    }
    const stop = observePty(fleet.subscribe, changed);
    changed();
    return stop;
  }, [target, mode]);
  return {
    revision,
    binding: projection && JSON.stringify([revision, target]),
    current: () => !!projection && revision === serial.current && read() === projection,
  };
}
