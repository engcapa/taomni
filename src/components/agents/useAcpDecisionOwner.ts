import { useLayoutEffect, useRef, useSyncExternalStore } from "react";
import type { AcpTarget } from "../../lib/orchestration/acpControl";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import {
  activeAcpTask, finishSubmission, startSubmission, submission, watchSubmissions,
  type AcpAction, type Submission,
} from "./acpSubmissions";

interface Owner {
  target: AcpTarget;
  epoch: number;
  peer: string;
  capability: AcpAction;
  matches(task?: OrchestrationTask): boolean;
  withdraw(submitted: boolean): void;
}

interface Decision {
  controller: AbortController;
  withdrawn: boolean;
  prior?: Submission;
  submitted?: Submission;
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
    && activeAcpTask(state, taskId, owner.capability) && state.capabilities.includes(owner.capability)
    && state.acpV2Peer?.peerRef === owner.peer
    && owner.matches(state.tasks.find((task) => task.id === taskId));
}

// Observe transitions directly. A revoked permission, hidden window or
// different peer may already be restored by the time React renders again.
// An IPC write in flight cannot be recalled. Hold its slot until it settles.
export function useAcpDecisionOwner(owner: Owner) {
  const { generation, taskId, dispatchId } = owner.target;
  const key = JSON.stringify([generation, taskId, dispatchId, owner.capability]);
  const write = useSyncExternalStore(watchSubmissions, () => submission(key));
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
      latest.current.withdraw(!!decision?.submitted);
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

  function begin(inspect = false): Decision | undefined {
    if (!active.current || pending.current || !permitted(owner)) return;
    const prior = submission(key);
    if (prior?.pending || (prior && !inspect) || (inspect && owner.capability === "acp.interrupt" && !prior)) return;
    const next = { controller: new AbortController(), withdrawn: false, prior };
    pending.current = next;
    return next;
  }

  function current(decision: Decision) {
    return active.current && pending.current === decision && !decision.withdrawn && permitted(owner)
      && submission(key) === (decision.submitted ?? decision.prior);
  }

  function verified(decision: Decision) {
    if (!current(decision) || decision.submitted) return false;
    if (decision.prior) finishSubmission(decision.prior, true);
    decision.prior = undefined;
    return true;
  }

  function submit(decision: Decision) {
    if (decision.prior || decision.submitted || !current(decision)) return false;
    decision.submitted = startSubmission(key, owner.target);
    return !!decision.submitted;
  }

  function finish(decision: Decision, acknowledged = false) {
    // Even a discarded panel has to release its own outstanding write.
    if (decision.submitted) finishSubmission(decision.submitted, acknowledged && current(decision));
    if (pending.current !== decision) return false;
    pending.current = null;
    return active.current;
  }

  return {
    begin, current, verified, submit, finish, waiting: !!write?.pending, needsReview: !!write && !write.pending,
    canChoose: () => active.current && !pending.current && !submission(key) && permitted(owner),
  };
}
