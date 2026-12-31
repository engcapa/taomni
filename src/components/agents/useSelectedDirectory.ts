import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { selectedDirectory } from "../../lib/orchestration/localPlan";
import {
  allowDirectory, awaitingCollection, directoryHistory, dismissDirectory, inspectDirectory, validChoice,
  withdrawDirectory, type DirectoryChoice, type DirectoryOwner, type DirectoryRecord, type DirectoryReview,
} from "../../lib/orchestration/selectedDirectory";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { useDeadline } from "./FleetApproval";
import { active, owned, security, type DisclosureTask } from "./useDisclosureOwner";

export type DirectoryPanel = DisclosureTask & { subscriptionId: string; live: boolean };
type Activity = "refresh" | "inspect" | "allow" | "revoke";
type Notice = "expired" | "discarded" | "failed" | "unknown" | "lost";
type Focus = "relative" | "discard" | "refresh";
const empty = { relative: "", kind: "", maximum: "", clamped: false };
const initial = { names: false, recipient: false };

export function useSelectedDirectory(props: DirectoryPanel) {
  const { generation, task, subscriptionId, epoch } = props;
  const original: DirectoryOwner = {
    generation, runId: task.runId, revision: task.revision, subscriptionId,
    taskId: task.id, agentId: task.agentId, dispatchId: task.activeDispatchId ?? null,
  };
  const [draft, setDraft] = useState(empty);
  const [review, setReview] = useState<DirectoryReview>();
  const [consent, setConsent] = useState(initial);
  const [records, setRecords] = useState<DirectoryRecord[]>();
  const [activity, setActivity] = useState<Activity>();
  const [notice, setNotice] = useState<Notice>();
  const [focus, setFocus] = useState<Focus>();
  const mounted = useRef(false);
  const held = useRef<DirectoryReview | undefined>(undefined);
  const busy = useRef<Activity | undefined>(undefined);
  const sequence = useRef(0);
  const expired = useDeadline(review?.expiresAtMs);
  const current = records?.find(awaitingCollection);
  const maximum = Number(draft.maximum);
  const { relative, kind } = draft;
  const choice: DirectoryChoice | undefined = (kind === "regular-file" || kind === "directory")
    && String(maximum) === draft.maximum ? { relative, kind, maximum } : undefined;
  const inspectable = !!choice && validChoice(choice);
  const approved = consent.names && consent.recipient;

  function usable(ticket: number, live = false) {
    const s = fleet.getState();
    return mounted.current && ticket === sequence.current && security(vault.getState(), epoch)
      && s.subscriptionId === subscriptionId && owned(s, props, selectedDirectory)
      && (!live || (!document.hidden && active(s, props)));
  }

  function release() {
    const view = held.current;
    held.current = undefined;
    if (view) void dismissDirectory(original, view).catch(() => undefined);
  }

  function clear() {
    setReview(undefined);
    setConsent(initial);
    setDraft(empty);
  }

  function forget(reason: Notice) {
    sequence.current++;
    busy.current = undefined;
    release();
    clear();
    setActivity(undefined);
    setNotice(reason);
    if (reason === "unknown") setRecords(undefined);
    setFocus(reason === "unknown" ? "refresh" : "relative");
  }

  function discard() {
    if (!busy.current || busy.current === "inspect") forget("discarded");
  }

  useLayoutEffect(() => {
    mounted.current = true;
    const guard = () => {
      if (usable(sequence.current, true)) return;
      if (busy.current === "allow" || busy.current === "revoke") forget("unknown");
      else if (busy.current === "inspect" || held.current) forget("discarded");
      else if (document.hidden) setDraft(empty);
    };
    const stop = fleet.subscribe(guard);
    const unwatch = vault.subscribe(guard);
    document.addEventListener("visibilitychange", guard);
    return () => {
      mounted.current = false;
      sequence.current++;
      stop();
      unwatch();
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
      try {
        const rows = await directoryHistory(original);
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
  }, [activity, review, records, current, notice]);

  async function perform(action: Activity) {
    if (busy.current || !usable(sequence.current, action !== "refresh")) return;
    if (action === "inspect" && (review || current || !records || !inspectable)) return;
    if (action === "allow" && (!review || !approved || held.current !== review)) return;
    if (action === "revoke" && (!current || review || current.state === "cancelling")) return;
    if (action === "refresh" && review) return;
    const ticket = ++sequence.current;
    busy.current = action;
    setActivity(action);
    setNotice(undefined);
    try {
      if (action === "inspect" && choice) {
        const proposed = await inspectDirectory(original, choice);
        if (!usable(ticket, true)) {
          void dismissDirectory(original, proposed).catch(() => undefined);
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
        operation = await allowDirectory(original, review, consent.names, consent.recipient);
      } else if (action === "revoke" && current) {
        operation = current.operationId;
        revoked = (await withdrawDirectory(original, operation)) === "revoked";
      } else if (action !== "refresh") throw new Error();
      if (!usable(ticket)) return;
      const rows = await directoryHistory(original);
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
      if (action === "inspect") {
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
      if (busy.current || held.current) return;
      setNotice(undefined);
      setDraft(next);
    },
    records, current, activity, notice, review, consent, setConsent, inspectable, approved, discard, perform, focus, setFocus,
  };
}
