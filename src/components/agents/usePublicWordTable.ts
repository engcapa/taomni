import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { publicWordTable } from "../../lib/orchestration/localPlan";
import { unclaimed, type Audience, type WorkbookRecord } from "../../lib/orchestration/publicWorkbook";
import {
  approveWord, checkWord, chooseWord, dismissWord, publicWordArea, reviewWord, revokeWord, wordHistory,
  type ChosenWord, type WordConsent, type WordDisclosure,
} from "../../lib/orchestration/publicWordTable";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { useDeadline } from "./FleetApproval";
import { active, owned, security, useDisclosureOwner, type DisclosureTask } from "./useDisclosureOwner";

export type WordTask = DisclosureTask;

type Session = WordTask & { subscriptionId: string };
type Action = "choose" | "preview" | "deliver" | "refresh" | "withdraw";
type Status = "expired" | "cancelled" | "failed" | "unknown" | "lost";
type Focus = "choose" | "table" | "discard" | "refresh";
const initial: WordConsent = { content: false, recipient: false };

export function useWordOwner(props: WordTask) {
  return useDisclosureOwner(props, publicWordTable);
}

export function usePublicWordTable(props: Session) {
  const { generation, subscriptionId, task, epoch } = props;
  const audience = (): Audience => ({
    generation, subscriptionId, taskId: task.id, agentId: task.agentId, runId: task.runId,
    dispatchId: task.activeDispatchId ?? null, context: crypto.randomUUID(),
  });
  const [history, setHistory] = useState<WorkbookRecord[]>();
  const [busy, setBusy] = useState<Action>();
  const [notice, setNotice] = useState<Status>();
  const [file, setFile] = useState<ChosenWord>();
  const [table, setTable] = useState("");
  const [range, setRange] = useState("");
  const [invalid, setInvalid] = useState(false);
  const [view, setView] = useState<WordDisclosure>();
  const [consent, setConsent] = useState<WordConsent>(initial);
  const [focus, setFocus] = useState<Focus>();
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
    return mounted.current && request.current === id && owned(s, props, publicWordTable) && s.subscriptionId === subscriptionId
      && security(vault.getState(), epoch) && (!approval || (!document.hidden && active(s, props)));
  }

  function release() {
    const original = selection.current;
    selection.current = undefined;
    if (original) void dismissWord(original).catch(() => undefined);
  }

  function clear() {
    setFile(undefined);
    setTable("");
    setRange("");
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
        const rows = await wordHistory(audience());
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
      const operation = checkWord(target, file, view);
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
    if (kind === "preview" && (!file || view || !publicWordArea(range, file.file.tables[Number(table) - 1]))) {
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
        const picked = await chooseWord(target);
        if (!current(id, true)) {
          void dismissWord(target, picked?.review).catch(() => undefined);
          return;
        }
        if (!picked) return discard("cancelled");
        setFile(picked);
        setFocus("table");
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
        const offer = await reviewWord(original, file, Number(table), range);
        if (!current(id, true)) return;
        await checkWord(original, file, offer);
        if (!current(id, true)) return;
        setView(offer);
        setConsent(initial);
        setFocus("discard");
        return;
      }
      let operation: string | undefined;
      if (kind === "deliver" && file && view && original) {
        clear();
        operation = await approveWord(original, file, view, consent, () => current(id, true));
        selection.current = undefined;
      }
      const withdrawing = kind === "withdraw" ? open?.operationId : undefined;
      if (withdrawing) await revokeWord(audience(), withdrawing);
      if (!current(id)) return;
      const rows = await wordHistory(audience());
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
    file, view, table, range, consent, busy, history, open, complete, expired, notice, invalid, focus,
    setConsent, perform, discard, setFocus,
    chooseTable(next: string) { setTable(next); setRange(""); setInvalid(false); },
    editRange(next: string) { setRange(next); setInvalid(false); },
  };
}
