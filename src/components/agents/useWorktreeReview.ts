import { useContext, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { includeGraph, selectedDirectory } from "../../lib/orchestration/localPlan";
import {
  awaitingCollection, type SealedReview, type WorktreeOwner, type WorktreeRecord,
} from "../../lib/orchestration/worktreeDisclosure";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { useDeadline } from "./FleetApproval";
import { active, owned, security, type DisclosureTask } from "./useDisclosureOwner";
import { WorktreeReviewOverlay } from "./worktreeReviewOverlay";

export type WorktreePanel = DisclosureTask & { subscriptionId: string; live: boolean };
type Activity = "refresh" | "inspect" | "read" | "allow" | "revoke";
type Notice = "expired" | "discarded" | "failed" | "unknown" | "lost";
type Focus = "relative" | "discard" | "refresh";

interface ReviewContract<D, C, R extends SealedReview, A> {
  action: typeof selectedDirectory | typeof includeGraph;
  empty: D;
  initial: A;
  choice: (draft: D) => C | undefined;
  inspect: (owner: WorktreeOwner, choice: C) => Promise<R>;
  read?: (owner: WorktreeOwner, view: R) => Promise<R>;
  complete: (view: R) => boolean;
  dismiss: (owner: WorktreeOwner, view: R) => Promise<void>;
  approved: (consent: A) => boolean;
  allow: (owner: WorktreeOwner, view: R, consent: A) => Promise<string>;
  withdraw: (owner: WorktreeOwner, operation: string) => Promise<string>;
  history: (owner: WorktreeOwner) => Promise<WorktreeRecord[]>;
}

// Directory disclosure is a single review. Include discovery advances one
// ticket at a time. Each view, response and cancellation stays with its owner.
export function useWorktreeReview<D extends object, C extends object, R extends SealedReview, A extends object>(
  props: WorktreePanel, contract: ReviewContract<D, C, R, A>,
) {
  const overlay = useContext(WorktreeReviewOverlay);
  const { empty, initial } = contract;
  const { generation, task, subscriptionId, epoch } = props;
  const original: WorktreeOwner = {
    generation, runId: task.runId, revision: task.revision, subscriptionId,
    taskId: task.id, agentId: task.agentId, dispatchId: task.activeDispatchId ?? null,
  };
  const [draft, setDraft] = useState<D>(empty);
  const [review, setReview] = useState<R>();
  const [consent, setConsent] = useState<A>(initial);
  const [records, setRecords] = useState<WorktreeRecord[]>();
  const [activity, setActivity] = useState<Activity>();
  const [notice, setNotice] = useState<Notice>();
  const [focus, setFocus] = useState<Focus>();
  const [firstVisibility, wakeInitialHistory] = useState(0);
  const mounted = useRef(false);
  const held = useRef<R | undefined>(undefined);
  const busy = useRef<Activity | undefined>(undefined);
  const sequence = useRef(0);
  const renderTicket = sequence.current;
  const expired = useDeadline(review?.expiresAtMs);
  const current = records?.find(awaitingCollection);
  const choice = contract.choice(draft);
  const inspectable = !!choice;
  const approved = !!review && contract.complete(review) && contract.approved(consent);

  function usable(ticket: number, live = false) {
    const s = fleet.getState();
    return mounted.current && ticket === sequence.current && security(vault.getState(), epoch)
      && s.subscriptionId === subscriptionId && owned(s, props, contract.action)
      && s.page === "feed" && !s.settingsOpen && !s.newRunOpen && !overlay?.blocked() && !document.hidden
      && s.runs.filter((row) => row.id === task.runId).length === 1
      && (!original.dispatchId || !s.tasks.some((row) => row.id !== task.id && row.activeDispatchId === original.dispatchId))
      && (!live || (props.live && active(s, props)));
  }

  function release() {
    const view = held.current;
    held.current = undefined;
    if (view) void contract.dismiss(original, view).catch(() => undefined);
  }

  function clear() {
    setReview(undefined);
    setConsent(initial);
    setDraft(empty);
  }

  function forget(reason: Notice, retireHistory = false) {
    sequence.current++;
    busy.current = undefined;
    release();
    clear();
    setActivity(undefined);
    setNotice(reason);
    if (reason === "unknown") setRecords(undefined);
    else if (retireHistory) {
      // A discarded inspection has not sent a delivery. An already empty
      // history contains no private receipt; all actual rows need readback.
      setRecords((rows) => reason === "discarded" && rows?.length === 0 ? rows : undefined);
    }
    // Never steal focus from the interrupting overlay or hidden page.
    setFocus(retireHistory ? undefined : reason === "unknown" || reason === "lost" ? "refresh" : "relative");
  }

  function discard() {
    if (usable(renderTicket) && (!busy.current || busy.current === "inspect" || busy.current === "read")) forget("discarded");
  }

  useLayoutEffect(() => {
    mounted.current = true;
    let hadOwner = usable(sequence.current);
    let hadLive = usable(sequence.current, true);
    let observedOwner = hadOwner;
    const guard = () => {
      const owner = usable(sequence.current);
      const live = usable(sequence.current, true);
      if (owner && !observedOwner) {
        // A detail born hidden has never held a visible review or received
        // a history receipt. Start its first independent read only on the
        // first actual visibility, not on each restoration after a loss.
        observedOwner = true;
        wakeInitialHistory((n) => n + 1);
      }
      const ownerLost = hadOwner && !owner;
      const liveLost = hadLive && !live;
      hadOwner = owner;
      hadLive = live;
      if (!ownerLost && !liveLost) return;
      // Observe transitions before React can batch a restoration. A sent
      // decision is unknown, not cancelled; late readback cannot revive it.
      if (busy.current === "allow" || busy.current === "revoke") forget("unknown", ownerLost);
      else if (busy.current === "inspect" || busy.current === "read" || held.current) forget("discarded", ownerLost);
      else if (ownerLost) forget("lost", true);
      else setDraft(empty);
    };
    const stop = fleet.subscribe(guard);
    const unwatch = vault.subscribe(guard);
    const closeOverlay = overlay?.subscribe(guard);
    document.addEventListener("visibilitychange", guard);
    guard();
    return () => {
      mounted.current = false;
      sequence.current++;
      stop();
      unwatch();
      closeOverlay?.();
      document.removeEventListener("visibilitychange", guard);
      release();
    };
  }, []);

  useLayoutEffect(() => {
    if (expired && review) forget("expired");
  }, [expired, review]);

  // Poll only for an outstanding operation. Polls never start, retry or
  // infer disclosure. Manual refresh is mandatory after an unknown send.
  useEffect(() => {
    if (activity || review || (records ? !current : notice)) return;
    const ticket = sequence.current;
    let ended = false;
    const read = async () => {
      if (ended || !usable(ticket)) return;
      try {
        const rows = await contract.history(original);
        if (!ended && usable(ticket)) setRecords(rows);
      } catch {
        if (ended || !usable(ticket)) return;
        setRecords(undefined);
        setNotice("lost");
      }
    };
    const timer = records ? window.setTimeout(() => void read(), 1500) : undefined;
    if (!records) void read();
    return () => { ended = true; window.clearTimeout(timer); };
  }, [activity, review, records, current, notice, firstVisibility]);

  async function perform(action: Activity) {
    if (busy.current || !usable(renderTicket, action !== "refresh")) return;
    if (action === "inspect" && (review || current || !records || !inspectable)) return;
    if (action === "read" && (!review || !contract.read || contract.complete(review) || held.current !== review)) return;
    if (action === "allow" && (!review || !approved || held.current !== review)) return;
    if (action === "revoke" && (!current || review || current.state === "cancelling")) return;
    if (action === "refresh" && review) return;
    const ticket = ++sequence.current;
    busy.current = action;
    setActivity(action);
    setNotice(undefined);
    try {
      if (action === "inspect" || action === "read") {
        let proposed: R;
        if (action === "read") {
          if (!review || !contract.read) throw new Error();
          if (review.expiresAtMs <= Date.now()) return forget("expired");
          held.current = undefined;
          proposed = await contract.read(original, review);
        } else {
          if (!choice) throw new Error();
          proposed = await contract.inspect(original, choice);
        }
        if (!usable(ticket, true)) {
          void contract.dismiss(original, proposed).catch(() => undefined);
          return;
        }
        held.current = proposed;
        setReview(proposed);
        setConsent(initial);
        setFocus("discard");
        return;
      }
      let operation: string | undefined;
      let revoked = false;
      if (action === "allow" && review) {
        if (review.expiresAtMs <= Date.now()) return forget("expired");
        // The in-flight decision must not become an editable preview again.
        held.current = undefined;
        clear();
        operation = await contract.allow(original, review, consent);
      } else if (action === "revoke" && current) {
        operation = current.operationId;
        revoked = (await contract.withdraw(original, operation)) === "revoked";
      } else if (action !== "refresh") throw new Error();
      if (!usable(ticket)) return;
      const rows = await contract.history(original);
      if (!usable(ticket)) return;
      const row = rows.find((r) => r.operationId === operation && r.dispatchId === original.dispatchId);
      if (operation && (!row || (revoked && row.state !== "revoked")
        || (action === "revoke" && !["revoked", "cancelling", "cancelled", "failed", "interrupted", "unconfirmed"].includes(row.state)))) {
        throw new Error();
      }
      setRecords(rows);
      setFocus("refresh");
    } catch {
      if (!usable(ticket)) return;
      if (action === "read") {
        forget("failed");
      } else if (action === "inspect") {
        setNotice("failed");
        setFocus("relative");
      } else {
        setRecords(undefined);
        setNotice(action === "refresh" ? "lost" : "unknown");
        setFocus("refresh");
      }
    } finally {
      if (mounted.current && ticket === sequence.current) {
        busy.current = undefined;
        setActivity(undefined);
      }
    }
  }

  return {
    draft, change(next: typeof draft) {
      if (!usable(renderTicket, true) || busy.current || held.current) return;
      setNotice(undefined);
      setDraft(next);
    },
    records, current, activity, notice, review, consent, setConsent(next: A) {
      if (usable(renderTicket, true) && !busy.current && review && held.current === review) setConsent(next);
    }, inspectable, approved, discard, perform, focus, setFocus,
  };
}
