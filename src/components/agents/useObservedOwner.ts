import { useLayoutEffect, useReducer, useRef } from "react";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import type { OrchestrationUiState } from "../../stores/orchestrationStore";
import { observeOwner } from "../../stores/observedOwner";

export function useObservedOwner(
  target: string | undefined, resolve: (state: OrchestrationUiState, target: string) => string | null,
) {
  const serial = useRef(0);
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  const read = () => !target ? null : resolve(fleet.getState(), target);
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
    const stop = observeOwner(fleet.subscribe, changed);
    changed();
    return stop;
  }, [target, resolve]);
  return {
    revision,
    binding: projection && JSON.stringify([revision, target]),
    current: () => !!projection && revision === serial.current && read() === projection,
  };
}
