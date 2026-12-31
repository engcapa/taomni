// One lifecycle for short-lived local file disclosures. The adapter owns
// the action, protocol, data shape and consent proof. Nothing persists.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { publicWordTable, publicArchive } from "../../lib/orchestration/localPlan";
import { unclaimed, type Audience, type WorkbookRecord } from "../../lib/orchestration/publicWorkbook";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { useDeadline } from "./FleetApproval";
import { active, owned, security, type DisclosureTask } from "./useDisclosureOwner";

type Session = DisclosureTask & { subscriptionId: string };
type Action = "choose" | "preview" | "deliver" | "refresh" | "withdraw";
type Status = "expired" | "cancelled" | "failed" | "unknown" | "lost";
type Focus<First extends string> = "choose" | First | "discard" | "refresh";
interface Consent { content: boolean; recipient: boolean }
const initial: Consent = { content: false, recipient: false };

interface TimedChoice { review: string; expiresAtMs: number }
interface SessionApi<Choice extends TimedChoice, View extends Choice, Selection, First extends string> {
  action: typeof publicWordTable | typeof publicArchive;
  first: First;
  empty: Selection;
  valid(file: Choice, input: Selection): boolean;
  choose(b: Audience): Promise<Choice | null>;
  review(b: Audience, file: Choice, input: Selection): Promise<View>;
  check(b: Audience, file: Choice, view?: View): Promise<void>;
  approve(b: Audience, file: Choice, view: View, consent: Consent, live: () => boolean): Promise<string>;
  dismiss(b: Audience, review?: string): Promise<void>;
  history(b: Audience): Promise<WorkbookRecord[]>;
  revoke(b: Audience, id: string): Promise<string>;
}

export function useDisclosureSession<Choice extends TimedChoice, View extends Choice, Selection, First extends string>(
  props: Session, api: SessionApi<Choice, View, Selection, First>,
) {
  const { generation, subscriptionId, task, epoch } = props;
  const audience = (): Audience => ({
    generation, subscriptionId, taskId: task.id, agentId: task.agentId, runId: task.runId,
    dispatchId: task.activeDispatchId ?? null, context: crypto.randomUUID(),
  });
  const [history, setHistory] = useState<WorkbookRecord[]>();
  const [busy, setBusy] = useState<Action>();
  const [notice, setNotice] = useState<Status>();
  const [file, setFile] = useState<Choice>();
  const [selectionValue, setSelectionValue] = useState<Selection>(api.empty);
  const [invalid, setInvalid] = useState(false);
  const [view, setView] = useState<View>();
  const [consent, setConsent] = useState<Consent>(initial);
  const [focus, setFocus] = useState<Focus<First>>();
  const mounted = useRef(false);
  const request = useRef(0);
  const pending = useRef<Action | undefined>(undefined);
  const selection = useRef<Audience | undefined>(undefined);
  const checking = useRef<Promise<void> | undefined>(undefined);
  const deadline = (view ?? file)?.expiresAtMs;
  const expired = useDeadline(deadline);
  const pastDeadline = () => deadline != null && Date.now() >= deadline;
  const open = history?.find((item) => item.dispatchId === task.activeDispatchId && unclaimed(item));
  const complete = consent.content && consent.recipient;

  function current(id: number, approval = false) {
    const s = fleet.getState();
    return mounted.current && request.current === id && owned(s, props, api.action) && s.subscriptionId === subscriptionId
      && security(vault.getState(), epoch) && (!approval || (!document.hidden && active(s, props)));
  }

  function release() {
    const original = selection.current;
    selection.current = undefined;
    if (original) void api.dismiss(original).catch(() => undefined);
  }

  function clear() {
    setFile(undefined);
    setSelectionValue(api.empty);
    setInvalid(false);
    setView(undefined);
    setConsent(initial);
  }

  function discard(why: Status) {
    if (pending.current === "deliver") return;
    request.current++;
    checking.current = undefined;
    release();
    clear();
    pending.current = undefined;
    setBusy(undefined);
    setNotice(why);
    setFocus("choose");
  }

  useLayoutEffect(() => {
    mounted.current = true;
    // Observe each permission change even if React batches a close and
    // reopen into a single paint. Never resume a previous owner's ticket.
    const guard = () => {
      if (!selection.current || current(request.current, true)) return;
      if (pending.current !== "deliver") return discard("failed");
      request.current++;
      release();
      clear();
      pending.current = undefined;
      setBusy(undefined);
      setHistory(undefined);
      setNotice("unknown");
      setFocus("refresh");
    };
    const unwatch = fleet.subscribe(guard);
    const unwatchVault = vault.subscribe(guard);
    document.addEventListener("visibilitychange", guard);
    return () => {
      unwatch();
      unwatchVault();
      document.removeEventListener("visibilitychange", guard);
      mounted.current = false;
      request.current++;
      release();
    };
  }, []);

  useLayoutEffect(() => {
    if (file && expired) discard("expired");
  }, [expired, file]);

  // Poll the original receipt, never infer completion from an event or
  // retry an interrupted approval. A manual refresh resolves unknown sends.
  useEffect(() => {
    if (busy || file || (history && !open) || (!history && notice)) return;
    const id = request.current;
    let stopped = false;
    async function poll() {
      try {
        const rows = await api.history(audience());
        if (!stopped && current(id)) setHistory(rows);
      } catch {
        if (stopped || !current(id)) return;
        setHistory(undefined);
        setNotice("lost");
      }
    }
    const timer = history ? window.setTimeout(() => void poll(), 1500) : undefined;
    if (!history) void poll();
    return () => { stopped = true; window.clearTimeout(timer); };
  }, [history, busy, file, notice]);

  useEffect(() => {
    const target = selection.current;
    if (busy || expired || !file || !target) return;
    const id = request.current;
    let stopped = false;
    let timer: number;
    const inspect = async () => {
      if (stopped || !current(id, true)) return;
      // On resume the inspection timer can run before the deadline timer.
      // Compare the original clock before checking and again on return.
      if (pastDeadline()) return discard("expired");
      const operation = api.check(target, file, view);
      checking.current = operation;
      try {
        await operation;
        if (!stopped && current(id, true)) {
          if (pastDeadline()) return discard("expired");
          timer = window.setTimeout(() => void inspect(), 1800);
        }
      } catch {
        if (!stopped && current(id)) discard(pastDeadline() ? "expired" : "failed");
      } finally {
        if (checking.current === operation) checking.current = undefined;
      }
    };
    timer = window.setTimeout(() => void inspect(), 1800);
    return () => { stopped = true; window.clearTimeout(timer); };
  }, [busy, expired, file, view]);

  async function perform(kind: Action) {
    const opening = kind === "choose" || kind === "preview" || kind === "deliver";
    if (pending.current || !current(request.current, opening) || (opening && (!history || open))) return;
    if (opening && pastDeadline()) return discard("expired");
    if (kind === "choose" && selection.current) return;
    if (kind === "preview" && (!file || view || !api.valid(file, selectionValue))) {
      setInvalid(true);
      return;
    }
    if (kind === "deliver" && (!file || !view || expired || !complete)) return;
    if (kind === "withdraw" && (props.readOnly || !open || open.state === "cancelling")) return;
    const id = ++request.current;
    pending.current = kind;
    setBusy(kind);
    setNotice(undefined);
    try {
      if (kind === "choose") {
        const target = audience();
        selection.current = target;
        const picked = await api.choose(target);
        if (!current(id, true)) {
          void api.dismiss(target, picked?.review).catch(() => undefined);
          return;
        }
        if (!picked) return discard("cancelled");
        setFile(picked);
        setFocus(api.first);
        return;
      }
      if (checking.current) {
        try {
          await checking.current;
        } catch {
          if (!current(id, opening)) return;
          pending.current = undefined;
          return discard(pastDeadline() ? "expired" : "failed");
        }
      }
      if (!current(id, opening)) return;
      if (opening && pastDeadline()) {
        pending.current = undefined;
        return discard("expired");
      }
      const original = selection.current;
      if (kind === "preview" && original && file) {
        const offer = await api.review(original, file, selectionValue);
        if (!current(id, true)) return;
        await api.check(original, file, offer);
        if (!current(id, true)) return;
        setView(offer);
        setConsent(initial);
        setFocus("discard");
        return;
      }
      let operation: string | undefined;
      if (kind === "deliver" && file && view && original) {
        clear();
        operation = await api.approve(original, file, view, consent, () => current(id, true));
        selection.current = undefined;
      }
      const withdrawing = kind === "withdraw" ? open?.operationId : undefined;
      if (withdrawing) await api.revoke(audience(), withdrawing);
      if (!current(id)) return;
      const rows = await api.history(audience());
      if (!current(id)) return;
      if (operation && !rows.some((r) => r.dispatchId === task.activeDispatchId && r.operationId === operation)) throw new Error();
      if (withdrawing && !rows.some((r) => r.dispatchId === task.activeDispatchId && r.operationId === withdrawing
        && ["revoked", "cancelled", "cancelling"].includes(r.state))) throw new Error();
      setHistory(rows);
      setFocus(withdrawing ? "choose" : "refresh");
    } catch {
      if (!current(id)) return;
      release();
      clear();
      const uncertain = kind === "deliver" || kind === "withdraw";
      if (uncertain || kind === "refresh") setHistory(undefined);
      setNotice(uncertain ? "unknown" : kind === "refresh" ? "lost" : "failed");
      setFocus(uncertain || kind === "refresh" ? "refresh" : "choose");
    } finally {
      if (mounted.current && request.current === id) {
        pending.current = undefined;
        setBusy(undefined);
      }
    }
  }

  return {
    file, view, selectionValue, consent, busy, history, open, complete, expired, notice, invalid, focus,
    setConsent, perform, discard, setFocus,
    edit(next: Selection) {
      if (pending.current || !file || view || !current(request.current, true)) return;
      setSelectionValue(next);
      setInvalid(false);
    },
  };
}
