import { useLayoutEffect, useRef, useState } from "react";
import { orchestrationRequest, type OrchestrationTask } from "../../lib/orchestration/ipc";
import {
  handoffDecision, selectableHandoffFields, handoffSelection, handoffTarget, readHandoffPreview, readHandoffReceipt,
  type HandoffField, type HandoffMode, type HandoffPreview, type HandoffPurpose, type HandoffReceipt,
} from "../../lib/orchestration/taskHandoff";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { useDeadline } from "./FleetApproval";

type Notice = "changed" | "expired" | "rejected" | "unavailable" | "receiptUnknown";

export function taskBinding(task: OrchestrationTask) {
  return JSON.stringify([task.runId, task.id, task.revision, task.updatedAtMs, task.state, task.agentId,
    task.activeDispatchId, task.attemptCount, task.slotHeld, task.dispatchState, task.requestedScope]);
}

export function useTaskHandoff(source: OrchestrationTask, targets: OrchestrationTask[], generation: string, epoch: number) {
  const [targetId, pick] = useState("");
  const [purpose, choose] = useState<HandoffPurpose | "">("");
  const [fields, setFields] = useState<HandoffField[]>([]);
  const [preview, show] = useState<HandoffPreview | null>(null);
  const [receipt, record] = useState<HandoffReceipt | null>(null);
  const [busy, work] = useState<"prepare" | HandoffMode | "refresh" | null>(null);
  const [notice, report] = useState<Notice | null>(null);
  const flight = useRef<string | null>(null);
  const alive = useRef(false);
  const binding = useRef("");
  const previousId = useRef<string | undefined>(undefined);
  const uncertainId = useRef<string | undefined>(undefined);
  const target = targets.find((row) => row.id === targetId);
  const selection = target && purpose && handoffSelection(source, target, purpose, fields);
  const expired = useDeadline(preview?.expiresAtMs);

  // A routine events.since refresh can replace the subscription after the
  // prepare event. Keep the original pair only while both task bindings,
  // the selected run, the desktop generation and the Vault remain current.
  const valid = () => {
    const state = useOrchestrationStore.getState();
    const vault = useVaultStore.getState();
    const from = state.tasks.find((row) => row.id === source.id);
    const to = state.tasks.find((row) => row.id === targetId);
    const observed = from?.handoff;
    const replaced = preview && observed?.handoffId && observed.handoffId !== previousId.current &&
      (observed.handoffId !== preview.handoffId || observed.recipient !== preview.targetThread ||
        observed.deliveryState !== "awaiting_confirmation");
    return !replaced && alive.current && state.connected && state.generation === generation &&
      state.selectedTaskId === source.id && state.windowLabel === "main" && state.page === "feed" &&
      state.runs.some((run) => run.id === source.runId && run.state === "active") &&
      !vault.requiresUnlock && vault.state !== "locked" && !vault.transitionPending && vault.securityEpoch === epoch &&
      !!from && taskBinding(from) === taskBinding(source) && from.handoff?.deliveryState !== "pending" &&
      !!to && handoffTarget(from, to) && binding.current === taskBinding(to);
  };

  function abandon(why: Notice) {
    flight.current = null;
    work(null);
    show(null);
    report(why);
    setFields([]);
    if (why === "changed") {
      pick("");
      binding.current = "";
    }
  }

  useLayoutEffect(() => {
    alive.current = true;
    return () => { alive.current = false; flight.current = null; };
  }, []);

  useLayoutEffect(() => {
    if (source.handoff?.deliveryState === "pending") {
      // An authoritative refresh can win the race with an IPC response.
      // There must be no orphaned spinner or second confirmation after that.
      if (busy && busy !== "refresh") {
        flight.current = null;
        work(null);
      }
      if (preview) show(null);
      if (notice) report(null);
      return;
    }
    if (receipt && source.handoff?.handoffId === receipt.handoffId && source.handoff.deliveryState === "injected") {
      record(null);
      return;
    }
    if (!targetId || receipt || notice === "receiptUnknown") return;
    const check = () => {
      if (!valid()) abandon("changed");
    };
    check();
    const data = useOrchestrationStore.subscribe(check);
    const vault = useVaultStore.subscribe(check);
    return () => { data(); vault(); };
  });

  useLayoutEffect(() => {
    if (expired && !flight.current) abandon("expired");
  }, [expired]);

  const editable = !busy && !preview && !receipt && notice !== "receiptUnknown";
  function select(id: string) {
    if (!editable) return;
    const row = targets.find((t) => t.id === id);
    binding.current = row ? taskBinding(row) : "";
    pick(row?.id ?? "");
    setFields([]);
    report(null);
  }

  function changePurpose(value: string) {
    if (!editable) return;
    choose(value === "diagnose" || value === "review" ? value : "");
    setFields([]);
    report(null);
  }

  function toggle(field: HandoffField) {
    if (!editable || !target || !purpose) return;
    report(null);
    setFields((old) => selectableHandoffFields(source, purpose).filter((item) => field === item ? !old.includes(item) : old.includes(item)));
  }

  async function prepare() {
    if (!target || !selection || !editable || flight.current) return;
    if (!valid()) return abandon("changed");
    const id = crypto.randomUUID();
    flight.current = id;
    previousId.current = source.handoff?.handoffId;
    work("prepare");
    report(null);
    const response = await orchestrationRequest<unknown>("handoff.prepare", selection, id);
    if (flight.current !== id || !valid()) return;
    flight.current = null;
    work(null);
    const result = readHandoffPreview(response, id, selection, target.agentId, Date.now(), source.activeDispatchId);
    if (!result) return abandon("unavailable");
    const observed = useOrchestrationStore.getState().tasks.find((row) => row.id === source.id)?.handoff;
    if (observed?.handoffId && observed.handoffId !== previousId.current &&
      (observed.handoffId !== result.handoffId || observed.recipient !== result.targetThread ||
        observed.deliveryState !== "awaiting_confirmation")) return abandon("changed");
    show(result);
  }

  async function refresh() {
    if (flight.current || !alive.current) return;
    const id = crypto.randomUUID();
    flight.current = id;
    work("refresh");
    const previous = useOrchestrationStore.getState().subscriptionId;
    await useOrchestrationStore.getState().refresh();
    if (flight.current !== id) return;
    flight.current = null;
    work(null);
    const latest = useOrchestrationStore.getState();
    const observed = latest.tasks.find((row) => row.id === source.id)?.handoff;
    if (notice === "receiptUnknown" && latest.connected && !latest.error && latest.subscriptionId !== previous &&
      observed?.handoffId && observed.handoffId === uncertainId.current && observed.recipient === targetId) {
      if (observed.deliveryState === "rejected") report("rejected");
      else if (observed.deliveryState === "awaiting_confirmation") abandon("changed");
    }
  }

  async function decide(mode: HandoffMode) {
    if (!preview || flight.current || receipt) return;
    if (!valid()) return abandon("changed");
    if (preview.expiresAtMs <= Date.now()) return abandon("expired");
    const id = crypto.randomUUID();
    flight.current = id;
    work(mode);
    const response = await orchestrationRequest<unknown>("handoff.confirm", handoffDecision(preview, mode), id);
    if (flight.current !== id || !valid()) return;
    flight.current = null;
    work(null);
    show(null);
    setFields([]);
    const next = readHandoffReceipt(response, id, preview.handoffId, mode);
    if (!next) {
      // A missing or malformed response may have followed a committed send.
      // Offer a status refresh only. Never repeat the delivery automatically.
      uncertainId.current = preview.handoffId;
      report("receiptUnknown");
      return;
    }
    if (next.deliveryState === "pending") record(next);
    else report("rejected");
    await refresh();
  }

  return {
    targetId, target, purpose, fields, selection, preview: expired ? null : preview, receipt,
    busy, notice, editable, select, choose: changePurpose, toggle, prepare, decide, refresh,
  };
}
