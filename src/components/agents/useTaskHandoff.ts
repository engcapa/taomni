import { useLayoutEffect, useRef, useState } from "react";
import { orchestrationRequest, type OrchestrationTask } from "../../lib/orchestration/ipc";
import {
  handoffDecision, selectableHandoffFields, handoffSelection, readHandoffPreview, readHandoffReceipt,
  type HandoffField, type HandoffMode, type HandoffPreview, type HandoffPurpose, type HandoffReceipt,
} from "../../lib/orchestration/taskHandoff";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { useDeadline } from "./FleetApproval";
import {
  fieldMask, handoffOwner, matchingDelivery, matchingRecipient, observedReview, precedingSummary, taskBinding, type ExpectedDelivery,
} from "./handoffOwner";
import { security } from "./useDisclosureOwner";

type Notice = "changed" | "expired" | "rejected" | "unavailable" | "receiptUnknown";
type Action = "prepare" | HandoffMode | "refresh";
type Pending = HandoffReceipt & ExpectedDelivery;

export function useTaskHandoff(source: OrchestrationTask, targets: OrchestrationTask[], generation: string, epoch: number) {
  const [targetId, pick] = useState("");
  const [purpose, choose] = useState<HandoffPurpose | "">("");
  const [fields, setFields] = useState<HandoffField[]>([]);
  const [preview, show] = useState<HandoffPreview | null>(null);
  const [receipt, record] = useState<Pending | null>(null);
  const [busy, work] = useState<Action | null>(null);
  const [notice, report] = useState<Notice | null>(null);
  const [visible, reveal] = useState(!document.hidden);
  const loading = fleet((s) => s.loading);
  const flight = useRef<string | null>(null);
  const alive = useRef(false);
  const binding = useRef("");
  const previous = useRef<string | null>(null);
  const active = useRef<HandoffPreview | null>(null);
  const submitted = useRef<ExpectedDelivery | null>(null);
  const uncertain = useRef<ExpectedDelivery | null>(null);
  const expected = () => submitted.current ?? uncertain.current ?? receipt;
  const target = targets.find((row) => row.id === targetId);
  const selection = target && purpose && handoffSelection(source, target, purpose, fields);
  const expired = useDeadline(preview?.expiresAtMs);

  const owned = () => alive.current && !document.hidden && security(vault.getState(), epoch) &&
    handoffOwner(fleet.getState(), source, generation);
  const ready = () => owned() && !fleet.getState().loading;

  function valid(review: HandoffPreview | null) {
    const state = fleet.getState();
    const from = state.tasks.find((row) => row.id === source.id);
    if (!owned() || !from || from.handoff?.deliveryState === "pending" ||
      !matchingRecipient(state, from, targetId, binding.current)) return false;
    if (!review) return true;
    if (observedReview(from.handoff, review)) {
      previous.current = null;
      return true;
    }
    // The prepare reply can beat the first list event. Once this review
    // appears, losing it or reverting to that earlier summary retires it.
    return previous.current !== null && previous.current === precedingSummary(state, from.handoff);
  }

  function clearDraft() {
    active.current = null;
    previous.current = null;
    binding.current = "";
    pick("");
    choose("");
    show(null);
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
      const observed = fleet.getState().tasks.find((row) => row.id === source.id)?.handoff;
      const waiting = expected();
      if (observed?.deliveryState === "pending" || (waiting && observed?.deliveryState === "injected")) {
        if (!matchingDelivery(source, observed, waiting, fleet.getState().tasks)) {
          if (waiting) uncertain.current = waiting;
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
          record({ recipient: observed.recipient, deliveryState: "pending", mask: fieldMask(observed.fields),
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
    document.addEventListener("visibilitychange", check);
    return () => {
      document.removeEventListener("visibilitychange", check);
      data();
      user();
    };
  });

  useLayoutEffect(() => {
    if (expired && !flight.current) abandon("expired");
  }, [expired]);

  const editable = visible && !loading && !busy && !preview && !receipt && notice !== "receiptUnknown";
  function select(id: string) {
    if (!editable || !ready()) return;
    const row = targets.find((t) => t.id === id);
    binding.current = row ? taskBinding(row) : "";
    pick(row?.id ?? "");
    setFields([]);
    report(null);
  }

  function changePurpose(value: string) {
    if (!editable || !ready()) return;
    choose(value === "diagnose" || value === "review" ? value : "");
    setFields([]);
    report(null);
  }

  function toggle(field: HandoffField) {
    if (!editable || !target || !purpose || !ready()) return;
    report(null);
    setFields((old) => selectableHandoffFields(source, purpose).filter((item) => field === item ? !old.includes(item) : old.includes(item)));
  }

  async function prepare() {
    if (!target || !selection || !editable || flight.current || !ready()) return;
    if (!valid(null)) return abandon("changed");
    const id = crypto.randomUUID();
    flight.current = id;
    previous.current = precedingSummary(fleet.getState(), source.handoff);
    work("prepare");
    report(null);
    const response = await orchestrationRequest<unknown>("handoff.prepare", selection, id);
    if (flight.current !== id) return;
    flight.current = null;
    work(null);
    const result = readHandoffPreview(response, id, selection, target.agentId, Date.now(), source);
    if (!result) return abandon("unavailable");
    if (!valid(result)) return abandon("changed");
    active.current = result;
    show(result);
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
      fieldMask(observed.fields) === sought.mask && (observed.omittedCount === undefined || observed.omittedCount === 0) &&
      ["rejected", "awaiting_confirmation"].includes(observed.deliveryState ?? "") && !sought.deliveryId) {
      uncertain.current = null;
      if (observed.deliveryState === "rejected") report("rejected");
      else abandon("changed");
    }
  }

  async function decide(mode: HandoffMode) {
    if (!preview || active.current !== preview || flight.current || receipt || !ready()) return;
    if (!valid(preview)) return abandon("changed");
    if (preview.expiresAtMs <= Date.now()) return abandon("expired");
    const id = crypto.randomUUID();
    flight.current = id;
    const mask = fieldMask(preview.selection.fields);
    submitted.current = { handoffId: preview.handoffId, recipient: preview.targetThread, mask };
    work(mode);
    const response = await orchestrationRequest<unknown>("handoff.confirm", handoffDecision(preview, mode), id);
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

  const summary = matchingDelivery(source, source.handoff, expected(), fleet.getState().tasks) ? source.handoff : null;
  return {
    targetId, target, purpose, fields, selection, preview: expired ? null : preview, receipt, visible, summary,
    busy: busy ?? (loading ? "refresh" : null),
    notice, editable, select, choose: changePurpose, toggle, prepare, decide, refresh,
  };
}
