import { useLayoutEffect, useReducer, useRef } from "react";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import type { useCompositeOwner } from "./useCompositeOwner";

const required = [
  "billing.boundary", "billing.turnBoundary", "billing.sharedBoundary", "billing.periodWindows",
  "billing.independentPeriods", "billing.periodScan", "billing.periodRollover", "billing.accountRollover",
];

function permissions(state: ReturnType<typeof fleet.getState>) {
  if (state.loading || !required.every((name) => state.capabilities.includes(name))) return null;
  // Changes to the available consent paths change the meaning of the
  // comparison. Do not invalidate it for unrelated grants or reordering.
  const choices = state.capabilities.filter((name) =>
    name === "billing.independentLimit" || name.startsWith("billing.restricted"));
  return JSON.stringify([...new Set(choices)].sort());
}

export type IndependentOwner = { key: string; current: () => boolean };

// The base owner already watches every Vault, window, subscription and
// active task transition. Observe the extra billing grants synchronously
// so a revoked choice cannot survive a batched grant restoration.
export function useIndependentOwner(policy: ReturnType<typeof useCompositeOwner>): IndependentOwner | null {
  const serial = useRef(0);
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  const grants = fleet(permissions);
  const revision = serial.current;
  useLayoutEffect(() => {
    let previous = grants;
    const check = () => {
      const next = permissions(fleet.getState());
      if (next === previous) return;
      previous = next;
      serial.current++;
      redraw();
    };
    const stop = fleet.subscribe(check);
    check();
    return stop;
  }, []);
  if (!policy.allowed || grants === null) return null;
  return {
    key: JSON.stringify([policy.revision, revision]),
    current: () => policy.current() && serial.current === revision && permissions(fleet.getState()) === grants,
  };
}
