import { currentRefreshVersion, useOrchestrationStore as fleet, type OrchestrationUiState as State } from "./orchestrationStore";
import { expectTaskDecision, sequence, type DecisionEvent, type TaskDecision } from "./taskDecisionEvents";

// A command may refresh once. Do not follow an unrelated subscription or
// replace the contestant list while that refresh is still in flight.
function observeRefresh() {
  const start = fleet.getState();
  const version = currentRefreshVersion() + 1;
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
    current: () => !invalid && currentRefreshVersion() === version,
    renewed: () => renewed && renewed.subscriptionId !== start.subscriptionId ? renewed : undefined,
  };
}

// Whichever arrives first starts the same refresh. Keep the original owner
// until then, and keep checking the actor through publication and the reply.
export function watchTaskReadback(target: TaskDecision, flight: { current: () => boolean }, actor: () => boolean) {
  const source = fleet.getState();
  const owner = flight.current;
  let reading: Promise<void> | undefined;
  let observer: ReturnType<typeof observeRefresh> | undefined;
  let notice: DecisionEvent | undefined;
  const forget = expectTaskDecision({
    target,
    current: () => owner() && fleet.getState().tasks === source.tasks,
    read: begin,
  });
  function begin(event?: DecisionEvent) {
    forget();
    notice = event;
    const snapshot = observeRefresh();
    observer = snapshot;
    flight.current = () => actor() && snapshot.current();
    reading = fleet.getState().refresh();
    return reading;
  }
  return {
    stop() {
      forget();
      observer?.stop();
    },
    async verify(seq: string | undefined, evidence: number | string | undefined) {
      if (!reading && evidence === undefined) return false;
      await (reading ?? begin());
      const updated = observer?.renewed();
      if (!updated || !flight.current() || evidence === undefined) return false;
      return !notice || (notice.seq === seq && notice.evidence === evidence
        && sequence(updated.watermarkSeq) && BigInt(updated.watermarkSeq) >= BigInt(notice.seq));
    },
  };
}
