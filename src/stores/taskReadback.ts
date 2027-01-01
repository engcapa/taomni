import { useOrchestrationStore as fleet, type OrchestrationUiState as State } from "./orchestrationStore";

// A command may refresh once. Do not follow an unrelated subscription or
// replace the contestant list while that refresh is still in flight.
export function watchTaskReadback() {
  const start = fleet.getState();
  let invalid = false;
  let started = false;
  let renewed: State | undefined;
  const stop = fleet.subscribe((state) => {
    // Other listeners clear their own state inside the publication. A nested
    // notification can arrive first, with both loading flags already false.
    if (state.loading) started = true;
    else if (started && !renewed) renewed = state;
    const snapshot = renewed ?? start;
    if ((renewed && state.loading) || state.subscriptionId !== snapshot.subscriptionId || state.tasks !== snapshot.tasks) {
      invalid = true;
    }
  });
  return {
    stop,
    current: () => !invalid,
    renewed: () => !!renewed && renewed.subscriptionId !== start.subscriptionId,
  };
}
