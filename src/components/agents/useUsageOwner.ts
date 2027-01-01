import { useLayoutEffect, useReducer, useRef } from "react";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";

const prerequisites = {
  "billing.subscription": [],
  "billing.subscriptionInbox": ["billing.subscription"],
  "billing.comparisonScan": ["billing.subscription"],
  "billing.settlement": [],
  "billing.settlementWindow": ["billing.settlement"],
  "billing.settlementExtended": ["billing.settlement", "billing.settlementWindow"],
  "billing.inbox": [],
  "billing.delivery": ["billing.inbox"],
  "billing.deliveryPickup": ["billing.inbox", "billing.delivery"],
} as const;
type Grant = keyof typeof prerequisites;

function subscription(generation: string, epoch: number, grant?: Grant) {
  const state = fleet.getState();
  const user = vault.getState();
  return !document.hidden && state.page === "usage" && !state.settingsOpen && !state.newRunOpen
    && state.connected && state.windowLabel === "main" && !!generation && state.generation === generation
    && (!grant || (state.capabilities.includes(grant) && prerequisites[grant].every((name) => state.capabilities.includes(name))))
    && state.capabilities.includes("usage-ledger") && user.securityEpoch === epoch
    && user.state === "unlocked" && !user.transitionPending && !user.requiresUnlock
    ? state.subscriptionId : null;
}

// Observe every transition. A brief lock followed by an unlock can otherwise
// leave an earlier confirmation mounted with the same final store values.
export function useUsageOwner(generation: string, epoch: number, grant?: Grant) {
  const serial = useRef(0);
  const [, redraw] = useReducer((value: number) => value + 1, 0);
  const owner = subscription(generation, epoch, grant);
  const version = serial.current;
  useLayoutEffect(() => {
    let previous = owner;
    const check = () => {
      const next = subscription(generation, epoch, grant);
      if (previous === next) return;
      previous = next;
      serial.current++;
      redraw();
    };
    const stopFleet = fleet.subscribe(check);
    const stopVault = vault.subscribe(check);
    document.addEventListener("visibilitychange", check);
    check();
    return () => {
      stopFleet();
      stopVault();
      document.removeEventListener("visibilitychange", check);
    };
  }, [generation, epoch, grant]);
  return {
    key: owner && JSON.stringify([generation, epoch, version]),
    current: () => !!owner && serial.current === version && owner === subscription(generation, epoch, grant),
  };
}
