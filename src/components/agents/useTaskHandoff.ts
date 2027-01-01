import { useLayoutEffect, useRef, useState } from "react";
import { orchestrationRequest, type OrchestrationTask } from "../../lib/orchestration/ipc";
import { readDatabaseHistory } from "../../lib/orchestration/databaseSession";
import {
  handoffDecision, selectableHandoffFields, handoffSelection, matchesHandoffRead, readHandoffPreview, readHandoffReceipt,
  type HandoffField, type HandoffMode, type HandoffPreview, type HandoffPurpose, type HandoffReceipt,
} from "../../lib/orchestration/taskHandoff";
import {
  portableCandidate, portableSelection, readPortablePreview, type TransferPreview,
} from "../../lib/orchestration/portableHandoff";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { useWorkspacePlatformStore as workspace } from "../../stores/workspacePlatformStore";
import { useDeadline } from "./FleetApproval";
import {
  conflictsWithAcknowledgment, itemIdentity, reviewIdentity, handoffOwner, matchingDelivery, matchingRecipient, observedReview, precedingSummary,
  rememberAcknowledgment, recipientBinding, type ExpectedDelivery,
} from "./handoffOwner";
import { security } from "./useDisclosureOwner";

type Notice = "changed" | "expired" | "rejected" | "unavailable" | "receiptUnknown" | "readUnknown";
type Action = "prepare" | HandoffMode | "refresh" | "verify";
type Pending = HandoffReceipt & ExpectedDelivery;
export type PortableDraft = { budget: string; includeSummary: boolean; includeRecent: boolean };

export function useTaskHandoff(source: OrchestrationTask, targets: OrchestrationTask[], generation: string, epoch: number) {
  const [targetId, pick] = useState("");
  const [purpose, choose] = useState<HandoffPurpose | "">("");
  const [fields, setFields] = useState<HandoffField[]>([]);
  const [draft, setDraft] = useState<PortableDraft | null>(null);
  const [preview, show] = useState<TransferPreview | null>(null);
  const [receipt, record] = useState<Pending | null>(null);
  const [inspectable, allowInspection] = useState(false);
  const inspection = useRef(false);
  const [busy, work] = useState<Action | null>(null);
  const [notice, report] = useState<Notice | null>(null);
  const [visible, reveal] = useState(!document.hidden);
  const loading = fleet((s) => s.loading);
  const flight = useRef<string | null>(null);
  const alive = useRef(false);
  const binding = useRef("");
  // The MariaDB column picker grants this particular subscription a
  // review. Carry its ID only on the two commands, never in the preview.
  const sourceOwner = useRef<string | null>(null);
  const sourceBinding = () => sourceOwner.current ? { sourceSubscriptionId: sourceOwner.current } : {};
  const previous = useRef<string | null>(null);
  const active = useRef<TransferPreview | null>(null);
  const submitted = useRef<ExpectedDelivery | null>(null);
  const uncertain = useRef<ExpectedDelivery | null>(null);
  const acknowledged = useRef<ExpectedDelivery[]>([]);
  const expected = () => submitted.current ?? uncertain.current ?? receipt;
  const target = targets.find((row) => row.id === targetId);
  const candidate = !!target && purpose === "review" && portableCandidate(source, target);
  const portable = target && purpose && draft && /^[0-9]{4,5}$/.test(draft.budget)
    ? portableSelection(source, target, purpose, fields, { budgetTokens: Number(draft.budget),
      includeSummary: draft.includeSummary, includeRecent: draft.includeRecent }) : null;
  const selection = draft ? portable : target && purpose && handoffSelection(source, target, purpose, fields);
  const expired = useDeadline(preview?.expiresAtMs);

  const owned = () => alive.current && !document.hidden && security(vault.getState(), epoch) &&
    handoffOwner(fleet.getState(), source, generation);
  const ready = () => owned() && !fleet.getState().loading;

  function valid(review: TransferPreview | null, observe = true) {
    const state = fleet.getState();
    const from = state.tasks.find((row) => row.id === source.id);
    if (sourceOwner.current && state.subscriptionId !== sourceOwner.current) return false;
    if (!owned() || !from || from.handoff?.deliveryState === "pending" ||
      !matchingRecipient(state, from, targetId, binding.current)) return false;
    if (!review) return true;
    if (observedReview(from.handoff, review)) {
      if (observe) previous.current = null;
      return true;
    }
    // The prepare reply can beat the first list event. Once this review
    // appears, losing it or reverting to that earlier summary retires it.
    return previous.current !== null && from.handoff?.handoffId !== review.handoffId &&
      previous.current === precedingSummary(state, from.handoff);
  }

  function retireInspection() {
    inspection.current = false;
    allowInspection(false);
  }

  function clearDraft() {
    retireInspection();
    active.current = null;
    previous.current = null;
    binding.current = "";
    sourceOwner.current = null;
    pick("");
    choose("");
    show(null);
    setDraft(null);
    setFields([]);
  }

  function abandon(why: Notice) {
    if (submitted.current) {
      // Do not release the write slot or retain its private choices. Only
      // a later status refresh can resolve a delivery that may have run.
      uncertain.current = submitted.current;
      why = "receiptUnknown";
    } else {
      flight.current = null;
      work(null);
    }
    clearDraft();
    report(why);
  }

  useLayoutEffect(() => {
    alive.current = true;
    return () => { alive.current = false; flight.current = null; };
  }, []);

  useLayoutEffect(() => {
    // Store notifications can withdraw and restore access in one React
    // batch. A synchronous check also retires the old button's handler.
    const check = () => {
      reveal(!document.hidden);
      if (!owned()) {
        if (receipt) {
          uncertain.current = receipt;
          record(null);
        }
        if (targetId || purpose || active.current || (flight.current && !submitted.current) || receipt) {
          abandon(uncertain.current ? "receiptUnknown" : "changed");
        }
        return;
      }
      const state = fleet.getState();
      const observed = state.tasks.find((row) => row.id === source.id)?.handoff;
      const waiting = expected();
      const conflict = conflictsWithAcknowledgment(source, observed, acknowledged.current, state.tasks);
      const matches = matchingDelivery(source, observed, waiting, state.tasks);
      if (!conflict && matches && observed?.deliveryState === "injected") {
        rememberAcknowledgment(acknowledged.current, observed);
      }
      // A previous acknowledgment may still be visible before the first
      // event for a newly prepared delivery on this subscription.
      const earlier = waiting && observed?.handoffId !== waiting.handoffId &&
        previous.current === precedingSummary(state, observed);
      if (conflict || observed?.deliveryState === "pending" || (waiting && !earlier && observed?.deliveryState === "injected")) {
        if (conflict || !matches || !observed) {
          if (waiting || conflict) uncertain.current = waiting ?? acknowledged.current[0];
          if (receipt) record(null);
          if (targetId || active.current || receipt) abandon("receiptUnknown");
          else report("receiptUnknown");
          return;
        }
        if (busy && busy !== "refresh") {
          flight.current = null;
          submitted.current = null;
          work(null);
        }
        if (preview || targetId || purpose) clearDraft();
        if (observed.deliveryState === "injected") {
          if (receipt) record(null);
        } else if (!receipt && observed.handoffId && observed.deliveryId) {
          record({ recipient: observed.recipient, deliveryState: "pending", mask: itemIdentity(observed.fields, observed.omittedCount),
            handoffId: observed.handoffId, deliveryId: observed.deliveryId });
        }
        if (notice) report(null);
        uncertain.current = null;
        return;
      }
      if (targetId && !receipt && !uncertain.current && !valid(active.current)) abandon("changed");
    };
    check();
    const data = fleet.subscribe(check);
    const user = vault.subscribe(check);
    const space = workspace.subscribe((next, prior) => {
      if (inspection.current && next.activeWorkspaceId !== prior.activeWorkspaceId) retireInspection();
    });
    document.addEventListener("visibilitychange", check);
    return () => {
      document.removeEventListener("visibilitychange", check);
      data();
      user();
      space();
    };
  });

  useLayoutEffect(() => {
    if (expired && (!flight.current || busy === "verify")) abandon("expired");
  }, [expired]);

  const editable = visible && !loading && !busy && !preview && !receipt && notice !== "receiptUnknown";
  function select(id: string) {
    if (!editable || !ready()) return;
    const row = targets.find((t) => t.id === id);
    binding.current = row ? recipientBinding(source, row) : "";
    pick(row?.id ?? "");
    setDraft(null);
    setFields([]);
    report(null);
  }

  function changePurpose(value: string) {
    if (!editable || !ready()) return;
    choose(value === "diagnose" || value === "review" ? value : "");
    setDraft(null);
    setFields([]);
    report(null);
  }

  function editPortable(value: PortableDraft | null) {
    if (!editable || !candidate || !ready() || !valid(null)) return;
    report(null);
    setFields([]);
    setDraft(value);
  }

  function toggle(field: HandoffField) {
    if (!editable || draft || !target || !purpose || !ready()) return;
    report(null);
    setFields((old) => selectableHandoffFields(source, purpose).filter((item) => field === item ? !old.includes(item) : old.includes(item)));
  }

  // A database history request is read-only. Withdrawal can supersede it
  // until the actual handoff.confirm request has been sent.
  async function verifyRead(review: HandoffPreview, id: string) {
    const read = review.sourceRead;
    if (!read) return false;
    work("verify");
    let verified = false;
    try {
      const rows = await readDatabaseHistory({ generation, taskId: source.id, dispatchId: read.dispatchId });
      verified = matchesHandoffRead(review, rows, Date.now());
    } catch {
      // Preserve only what is needed to withdraw the original preview.
    }
    if (flight.current !== id) return false;
    if (!ready() || !valid(review)) { abandon("changed"); return false; }
    if (review.expiresAtMs <= Date.now()) { abandon("expired"); return false; }
    if (verified) return true;
    const hidden = { ...review, sourceRead: undefined, selectedItems: [] };
    active.current = hidden;
    show(hidden);
    report("readUnknown");
    flight.current = null;
    work(null);
    return false;
  }

  async function prepare() {
    if (!target || !selection || !editable || flight.current || !ready()) return;
    if (!valid(null)) return abandon("changed");
    const id = crypto.randomUUID();
    flight.current = id;
    inspection.current = !!portable?.portable.includeRecent && fleet.getState().capabilities.includes("handoff.omitted");
    if (selection.fields.includes("mariadbReadIssue")) sourceOwner.current = fleet.getState().subscriptionId;
    const previousId = source.handoff?.handoffId;
    previous.current = precedingSummary(fleet.getState(), source.handoff);
    work("prepare");
    report(null);
    const response = await orchestrationRequest<unknown>("handoff.prepare", { ...selection, ...sourceBinding() }, id);
    if (flight.current !== id) return;
    const result = portable ? readPortablePreview(response, id, portable, source, target, Date.now())
      : readHandoffPreview(response, id, selection, target.agentId, Date.now(), source);
    if (!result || (portable && previousId === result.handoffId)) return abandon("unavailable");
    if (!valid(result)) return abandon("changed");
    active.current = result;
    allowInspection(inspection.current && "earlier" in result && result.omittedRanges.length > 0);
    show(result);
    if (!("earlier" in result) && result.sourceRead && !await verifyRead(result, id)) return;
    if (flight.current !== id) return;
    flight.current = null;
    work(null);
  }

  async function refresh() {
    if (flight.current || !ready()) return;
    const id = crypto.randomUUID();
    flight.current = id;
    work("refresh");
    const before = fleet.getState().subscriptionId;
    await fleet.getState().refresh();
    if (flight.current !== id) return;
    flight.current = null;
    work(null);
    const latest = fleet.getState();
    const observed = latest.tasks.find((row) => row.id === source.id)?.handoff;
    const sought = uncertain.current;
    if (sought && ready() && latest.subscriptionId !== before && observed?.handoffId === sought.handoffId &&
      observed.sourceTaskId === source.id && observed.recipient === sought.recipient &&
      itemIdentity(observed.fields, observed.omittedCount) === sought.mask &&
      observed.deliveryId == null && !sought.deliveryId &&
      ["rejected", "awaiting_confirmation"].includes(observed.deliveryState ?? "")) {
      uncertain.current = null;
      if (observed.deliveryState === "rejected") report("rejected");
      else abandon("changed");
    }
  }

  async function decide(mode: HandoffMode) {
    if (!preview || active.current !== preview || receipt || submitted.current || !ready() ||
      (flight.current && !(mode === "revoke" && busy === "verify")) ||
      (notice === "readUnknown" && mode !== "revoke")) return;
    if (!valid(preview)) return abandon("changed");
    if (preview.expiresAtMs <= Date.now()) return abandon("expired");
    const id = crypto.randomUUID();
    flight.current = id;
    if (mode === "native" && !("earlier" in preview) && preview.sourceRead && !await verifyRead(preview, id)) return;
    if (flight.current !== id) return;
    if (!ready() || !valid(preview)) return abandon("changed");
    if (preview.expiresAtMs <= Date.now()) return abandon("expired");
    retireInspection();
    const mask = reviewIdentity(preview);
    submitted.current = { handoffId: preview.handoffId, recipient: preview.targetThread, mask };
    work(mode);
    const response = await orchestrationRequest<unknown>("handoff.confirm", {
      ...handoffDecision(preview, mode), ...sourceBinding(),
    }, id);
    if (flight.current !== id) return;
    const sent = submitted.current;
    submitted.current = null;
    flight.current = null;
    work(null);
    if (active.current !== preview || !valid(preview)) {
      uncertain.current = sent;
      return abandon("receiptUnknown");
    }
    active.current = null;
    show(null);
    setDraft(null);
    setFields([]);
    const next = readHandoffReceipt(response, id, preview.handoffId, mode);
    if (!next) {
      uncertain.current = sent;
      return abandon("receiptUnknown");
    }
    if (next.deliveryState === "pending") record({ ...next, recipient: preview.targetThread, mask });
    else report("rejected");
    await refresh();
  }

  const summary = notice !== "receiptUnknown" && matchingDelivery(source, source.handoff, expected(), fleet.getState().tasks)
    ? source.handoff : null;
  return {
    targetId, target, purpose, fields, selection, preview: expired ? null : preview, receipt, visible, summary,
    busy: busy ?? (loading ? "refresh" : null),
    notice, editable, select, choose: changePurpose, toggle, prepare, decide, refresh,
    candidate, draft, editPortable, inspectable,
    inspectionCurrent: () => inspection.current && !!preview && active.current === preview && !flight.current &&
      !submitted.current && !uncertain.current && ready() && valid(preview, false),
  };
}
