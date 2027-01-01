import { useLayoutEffect, useRef, useState } from "react";
import type { publicDirectory, publicProfile, publicProfiles } from "../../lib/orchestration/localPlan";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { active, owned, security, type DisclosureTask } from "./useDisclosureOwner";

type Action = typeof publicDirectory | typeof publicProfile | typeof publicProfiles;
export type ProfileSessionProps = DisclosureTask & { subscriptionId: string; live: boolean };

export function profileSessionKey({ generation, epoch, task, subscriptionId, live }: ProfileSessionProps) {
  return JSON.stringify([generation, epoch, subscriptionId, live, task.id, task.agentId, task.runId, task.revision,
    task.activeDispatchId, task.slotHeld, task.operationId, task.state, task.dispatchState]);
}

// A subscription may be revoked and restored before React renders again.
// Invalidate existing handlers synchronously, including clicks in the same batch.
// Each panel is keyed by the original task and owner, including its live state.
export function useProfileAccess(props: ProfileSessionProps, action: Action, onLoss: () => void) {
  const owner = useRef(0);
  const [version, setVersion] = useState(0);

  function authorized() {
    const state = fleet.getState();
    return !document.hidden && owned(state, props, action)
      && state.subscriptionId === props.subscriptionId && security(vault.getState(), props.epoch)
      && active(state, props) === props.live;
  }

  useLayoutEffect(() => {
    let unavailable = false;
    const observe = () => {
      if (authorized()) {
        unavailable = false;
        return;
      }
      if (unavailable) return;
      unavailable = true;
      setVersion(++owner.current);
      onLoss();
    };
    const stopFleet = fleet.subscribe(observe);
    const stopVault = vault.subscribe(observe);
    document.addEventListener("visibilitychange", observe);
    observe();
    return () => {
      stopFleet();
      stopVault();
      document.removeEventListener("visibilitychange", observe);
    };
  }, []);

  return (sharing = false) => owner.current === version && authorized() && (!sharing || props.live);
}
