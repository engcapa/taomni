import { observeOwner } from "../../stores/observedOwner";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";

// A consent covers a single uninterrupted review. A later identical
// capability list cannot authorize an earlier scan or its receipt.
export function observePeriodAuthority(permitted: () => boolean, withdrawn: () => void) {
  const subscription = fleet.getState().subscriptionId;
  const available = () => !document.hidden && fleet.getState().subscriptionId === subscription && permitted();
  if (!available()) return;
  let active = true;
  let submitted = false;
  const current = () => active && available();
  const stop = observeOwner(fleet.subscribe, () => {
    if (current()) return;
    dispose();
    // budget.set now owns the ticket. Do not cancel the submitted write
    // or clear a newer review while waiting for the old receipt.
    if (!submitted) withdrawn();
  });
  function dispose() {
    if (!active) return;
    active = false;
    stop();
  }
  function submit() {
    if (submitted || !current()) return false;
    submitted = true;
    return true;
  }
  return { current, dispose, submit };
}

export type PeriodAuthority = NonNullable<ReturnType<typeof observePeriodAuthority>>;
