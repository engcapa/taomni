import { useLayoutEffect, useRef } from "react";
import type { AcpTarget } from "../../lib/orchestration/acpControl";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";

interface Owner {
  target: AcpTarget;
  epoch: number;
  peer: string;
  capability: "acp.cancel" | "acp.interrupt";
  matches(task?: OrchestrationTask): boolean;
  withdraw(submitted: boolean): void;
}

interface Decision {
  controller: AbortController;
  withdrawn: boolean;
  submitted: boolean;
}

function session() {
  const { subscriptionId, acpV2Peer } = fleet.getState();
  return JSON.stringify([subscriptionId, acpV2Peer]);
}

function permitted(owner: Owner) {
  const state = fleet.getState();
  const user = vault.getState();
  const { taskId, generation } = owner.target;
  return !document.hidden && user.state === "unlocked" && !user.requiresUnlock
    && !user.transitionPending && user.securityEpoch === owner.epoch && state.connected && !state.loading
    && !!state.subscriptionId && state.windowLabel === "main" && state.generation === generation
    && state.selectedTaskId === taskId && state.capabilities.includes(owner.capability)
    && state.acpV2Peer?.peerRef === owner.peer
    && owner.matches(state.tasks.find((task) => task.id === taskId));
}

// Observe transitions directly. A revoked permission, hidden window or
// different peer may already be restored by the time React renders again.
// An IPC write in flight cannot be recalled. Hold its slot until it settles.
export function useAcpDecisionOwner(owner: Owner) {
  const active = useRef(false);
  const pending = useRef<Decision | null>(null);
  const latest = useRef(owner);
  useLayoutEffect(() => { latest.current = owner; });
  useLayoutEffect(() => {
    active.current = true;
    let original = session();
    const check = () => {
      const next = session();
      if (original === next && permitted(latest.current)) return;
      original = next;
      const decision = pending.current;
      if (decision) {
        decision.withdrawn = true;
        decision.controller.abort();
      }
      latest.current.withdraw(decision?.submitted === true);
    };
    const stopFleet = fleet.subscribe(check);
    const stopVault = vault.subscribe(check);
    document.addEventListener("visibilitychange", check);
    return () => {
      active.current = false;
      stopFleet();
      stopVault();
      document.removeEventListener("visibilitychange", check);
      pending.current?.controller.abort();
      pending.current = null;
    };
  }, []);

  function begin(): Decision | undefined {
    if (!active.current || pending.current || !permitted(owner)) return;
    const next = { controller: new AbortController(), withdrawn: false, submitted: false };
    pending.current = next;
    return next;
  }

  function current(decision: Decision) {
    return active.current && pending.current === decision && !decision.withdrawn && permitted(owner);
  }

  function finish(decision: Decision) {
    if (pending.current !== decision) return false;
    pending.current = null;
    return active.current;
  }

  return { begin, current, finish, canChoose: () => active.current && !pending.current && permitted(owner) };
}
