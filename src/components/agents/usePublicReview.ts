import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import type { DatabaseRecord } from "../../lib/orchestration/databaseSession";
import { liveRecord } from "../../lib/orchestration/databaseSession";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { canApproveLocal, chat, documentOutline, followChapter } from "../../lib/orchestration/localPlan";
import type { OperationBinding } from "../../lib/orchestration/workerOperation";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { useDeadline } from "./FleetApproval";

export type PublicTask = { generation: string; epoch: number; task: OrchestrationTask; readOnly: boolean };
type Step = "load" | "review" | "confirm" | "dismiss" | "stop";
type Notice = "dismissed" | "expired" | "stale";
type Review = { review: string; expiresAtMs: number };

interface Actions<Offer extends Review, Row extends DatabaseRecord, Catalog> {
  action: typeof chat | typeof documentOutline | typeof followChapter;
  field: RefObject<HTMLElement | null>;
  canReview: boolean;
  ownerCurrent?: () => boolean;
  matches: (offer: Offer) => boolean;
  load: (binding: OperationBinding) => Promise<Catalog>;
  onLoad: (items: Catalog) => void;
  history: (binding: OperationBinding) => Promise<Row[]>;
  prepare: (binding: OperationBinding) => Promise<Offer>;
  decide: (binding: OperationBinding, offer: Offer, allow: boolean) => Promise<string | undefined>;
  stop: (binding: OperationBinding, operation: string) => Promise<void>;
  clearDraft: () => void;
}

// The panel is keyed by its original dispatch, revision and Vault epoch.
// A late preview must be retired with the binding that created it.
export function usePublicReview<Offer extends Review, Row extends DatabaseRecord, Catalog>(
  { generation, epoch, task, readOnly }: PublicTask, handlers: Actions<Offer, Row, Catalog>,
) {
  const { action, field } = handlers;
  const [rows, setRows] = useState<Row[]>();
  const [offer, setOffer] = useState<Offer>();
  const [consent, setConsent] = useState(false);
  const [busy, setBusy] = useState<Step>();
  const [notice, setNotice] = useState<Notice>();
  const binding = { generation, taskId: task.id, dispatchId: task.activeDispatchId ?? null };
  const live = !readOnly && !!binding.dispatchId && task.state === "running" && task.dispatchState === "active";
  const operation = rows?.find((r) => r.dispatchId === binding.dispatchId && liveRecord(r));
  const expired = useDeadline(offer?.expiresAtMs);
  const sequence = useRef(0);
  const pending = useRef(false);
  const mounted = useRef(false);
  const review = useRef<Offer | undefined>(undefined);
  const discard = useRef<HTMLButtonElement>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const focus = useRef<"field" | "discard" | "refresh" | null>(null);

  function current(ticket: number, starting = false) {
    const auth = vault.getState();
    const app = fleet.getState();
    const exact = app.tasks.find((item) => item.id === task.id);
    return mounted.current && sequence.current === ticket && (handlers.ownerCurrent?.() ?? true) && auth.securityEpoch === epoch
      && auth.state === "unlocked" && !auth.transitionPending && !auth.requiresUnlock
      && app.connected && app.windowLabel === "main" && app.generation === generation
      && exact && !exact.planOnly && exact.revision === task.revision && exact.agentId === task.agentId
      && exact.runId === task.runId && exact.activeDispatchId === task.activeDispatchId
      && exact.requestedScope?.includes(action) && (!starting || (live && exact.state === "running"
        && exact.dispatchState === "active" && canApproveLocal(exact, app.capabilities, action)
        && app.runs.some((run) => run.id === task.runId && run.state === "active")));
  }

  function retire() {
    const old = review.current;
    review.current = undefined;
    if (old) void handlers.decide(binding, old, false).catch(() => {});
  }

  function clear() {
    setConsent(false);
    handlers.clearDraft();
    setOffer(undefined);
  }

  useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; pending.current = false; sequence.current++; retire(); };
  }, []);

  useLayoutEffect(() => {
    if (!offer || !expired || pending.current) return;
    retire();
    clear();
    setNotice("expired");
    focus.current = "field";
  }, [offer, expired, busy]);

  useLayoutEffect(() => {
    if (busy || !focus.current) return;
    const next = focus.current === "discard" ? discard.current : focus.current === "field" ? field.current : null;
    focus.current = null;
    (next ?? refresh.current)?.focus({ preventScroll: true });
  }, [busy, offer, rows, notice]);

  async function update(ticket: number, reload: boolean, started?: string) {
    const history = await handlers.history(binding);
    if (!current(ticket)) return;
    if (started && !history.some((item) => item.dispatchId === binding.dispatchId && item.operationId === started)) {
      throw new Error();
    }
    setRows(history);
    if (reload && current(ticket, true)) {
      const choices = await handlers.load(binding);
      if (!current(ticket, true)) return;
      handlers.onLoad(choices);
    }
  }

  async function act(step: Step) {
    const starting = step === "confirm" || step === "review";
    if (pending.current || !current(sequence.current, starting)) return;
    if (starting && (!rows || operation || !handlers.canReview || notice === "stale")) return;
    if (step === "confirm" && (!consent || !offer || expired || !handlers.matches(offer))) return;
    const ticket = ++sequence.current;
    pending.current = true;
    setBusy(step);
    setNotice(undefined);
    try {
      if (step === "review") {
        const reply = await handlers.prepare(binding);
        if (!current(ticket, true)) {
          void handlers.decide(binding, reply, false).catch(() => {});
          return;
        }
        review.current = reply;
        setOffer(reply);
        setConsent(false);
        focus.current = "discard";
        return;
      }
      let started: string | undefined;
      if (step === "stop" && operation) await handlers.stop(binding, operation.operationId);
      if (offer && (step === "dismiss" || step === "confirm")) {
        review.current = undefined;
        clear();
        started = await handlers.decide(binding, offer, step === "confirm");
        if (!current(ticket)) return;
        if (!started) setNotice("dismissed");
      }
      if (!current(ticket)) return;
      if (step !== "load") focus.current = started || step === "stop" ? "refresh" : "field";
      await update(ticket, step === "load", started);
    } catch {
      if (current(ticket)) {
        retire();
        clear();
        setNotice("stale");
        focus.current = "refresh";
      }
    } finally {
      if (mounted.current && ticket === sequence.current) {
        pending.current = false;
        setBusy(undefined);
      }
    }
  }

  useEffect(() => { void act("load"); }, []);
  useEffect(() => {
    if (!operation || busy || offer || notice === "stale") return;
    const ticket = sequence.current;
    const timer = window.setTimeout(() => {
      if (!current(ticket) || pending.current) return;
      void update(ticket, false).catch(() => { if (current(ticket)) setNotice("stale"); });
    }, 1500);
    return () => window.clearTimeout(timer);
  }, [operation, busy, offer, notice]);

  return { live, binding, rows, operation, busy, expired, offer, notice, consent, setConsent, act, discard, refresh };
}
