import { useEffect, useRef, useState } from "react";
import type { Api, NetworkStatus, Preview, State } from "./control";

type Consent = NonNullable<Preview["review"]>;
type Approval = {
  controller: AbortController;
  consent: Consent;
  previous: NetworkStatus;
};

// Core persists a non-private first-use review before it emits
// browser-policy-changed and before the page socket can become ready.
// Only that one write can accompany this pending foreground admission.
// The host still consumes the one-shot review and authenticates the owner.
function matchesApproval(approval: Approval, identity: string, next?: NetworkStatus) {
  const { previous, consent } = approval;
  const oldRoute = previous.identities[identity];
  const route = next?.identities[identity];
  return next && oldRoute?.reviewRequired && route && !route.reviewRequired &&
    !previous.repairRequired && !next.repairRequired &&
    previous.policyRevision === consent.policyRevision && next.policyRevision === consent.policyRevision + 1 &&
    previous.sandboxPreference === next.sandboxPreference && previous.transportPolicy === next.transportPolicy &&
    previous.applicationRevision === next.applicationRevision && oldRoute.routeRevision === route.routeRevision &&
    oldRoute.resolvedRoute === consent.next && route.resolvedRoute === consent.next &&
    consent.next !== "blocked" && route.tabs === consent.tabs + 1;
}

export function usePageAdmissions(api: Api, state: State, identity: string, active: boolean, ready: boolean) {
  const [resolving, setResolving] = useState(false);
  const pending = useRef<AbortController | null>(null);
  const approval = useRef<Approval | null>(null);
  const linked = useRef(new Map<number, AbortController>());
  const policy = state.networkStatus;

  function cancel() {
    approval.current = null;
    pending.current?.abort();
    pending.current = null;
    setResolving(false);
  }
  function cancelLinked(tab: number) {
    linked.current.get(tab)?.abort();
    linked.current.delete(tab);
  }
  function clearLinked() {
    for (const load of linked.current.values()) load.abort();
    linked.current.clear();
  }
  useEffect(() => {
    cancel();
    return () => {
      pending.current?.abort();
      clearLinked();
    };
  }, [active, api, identity, state.hostInstance, state.revision, ready,
    policy?.applicationRevision, policy?.identities[identity]?.routeRevision]);
  useEffect(() => {
    const expected = approval.current;
    approval.current = null;
    if (!expected || expected.controller !== pending.current || !matchesApproval(expected, identity, policy)) cancel();
    clearLinked();
  }, [policy?.policyRevision]);

  function begin(tab: number, background: boolean) {
    const controller = new AbortController();
    cancelLinked(tab);
    if (background) linked.current.set(tab, controller);
    else {
      cancel();
      pending.current = controller;
      setResolving(true);
    }
    return controller;
  }
  function reviewed(controller: AbortController, consent: Consent) {
    if (controller === pending.current && policy && !controller.signal.aborted) {
      approval.current = { controller, consent, previous: policy };
    }
  }
  function finish(tab: number, controller: AbortController) {
    if (linked.current.get(tab) === controller) linked.current.delete(tab);
    if (pending.current === controller) cancel();
  }
  return { pending, resolving, begin, reviewed, finish, cancel, cancelLinked };
}
