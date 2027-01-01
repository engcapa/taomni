import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { publicDirectory } from "../../lib/orchestration/localPlan";
import {
  authorizeDirectory, directoryHistory, directoryPage, dismissDirectory, isPurpose,
  matchesSelection, reviewDirectory, revokeDirectory,
  type DirectoryOffer, type DirectoryReceipt, type DirectoryTarget, type Purpose,
} from "../../lib/orchestration/sessionDirectory";
import { liveName, maxProfiles, type Catalog, type ProfileAudience } from "../../lib/orchestration/publicProfileWire";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { useDeadline } from "./FleetApproval";
import { active, owned, security, type DisclosureTask } from "./useDisclosureOwner";

type Session = DisclosureTask & { subscriptionId: string; live: boolean };
type Action = "list" | "older" | "preview" | "start" | "refresh" | "withdraw";
type Notice = "owner" | "changed" | "failed" | "dismissed" | "unknown" | "lost";
type Focus = "open" | "source" | "preview" | "dismiss" | "refresh";

export function useSessionDirectory(props: Session) {
  const { generation, epoch, subscriptionId, task } = props;
  const audience = (): ProfileAudience => ({
    generation, subscriptionId, taskId: task.id, agentId: task.agentId, runId: task.runId,
    dispatchId: task.activeDispatchId ?? null, context: crypto.randomUUID(),
  });
  const [history, setHistory] = useState<DirectoryReceipt[]>();
  const [page, setPage] = useState<Catalog>();
  const [source, setSource] = useState("");
  const [purpose, setPurpose] = useState("");
  const [selected, setSelected] = useState<DirectoryTarget[]>([]);
  const [offer, setOffer] = useState<DirectoryOffer>();
  const [consent, setConsent] = useState(new Map<string, Purpose>());
  const [one, setOne] = useState(false);
  const [busy, setBusy] = useState<Action>();
  const [notice, setNotice] = useState<Notice>();
  const [focus, setFocus] = useState<Focus>();
  const mounted = useRef(false);
  const serial = useRef(0);
  const pending = useRef<Action | undefined>(undefined);
  const binding = useRef<ProfileAudience | undefined>(undefined);
  const inspecting = useRef<Promise<DirectoryOffer> | undefined>(undefined);
  const sent = useRef<number | undefined>(undefined);
  // Event handlers retain the render that exposed the operation. A store
  // change and immediate restoration may be batched into a single render.
  const owner = useRef(0);
  const [ownerVersion, setOwnerVersion] = useState(0);
  const expired = useDeadline(offer?.expiresAtMs);
  const open = history?.find((r) => r.dispatchId === task.activeDispatchId && liveName(r));
  const row = page?.items.find((r) => r.operationId === source);
  const addition: DirectoryTarget | undefined = isPurpose(purpose) && row?.status === "matches"
    ? { source: row, purpose } : undefined;
  const full = selected.length >= maxProfiles;
  const canAdd = !!addition && !full && matchesSelection([...selected, addition], 1);
  const complete = !!offer && !expired && one && consent.size === selected.length
    && selected.every((t) => consent.get(t.source.operationId) === t.purpose);

  function authorized() {
    const store = fleet.getState();
    return !document.hidden && owned(store, props, publicDirectory)
      && store.subscriptionId === subscriptionId && security(vault.getState(), epoch)
      && active(store, props) === props.live;
  }

  function current(id: number, approving = false) {
    return mounted.current && serial.current === id && owner.current === ownerVersion
      && authorized() && (!approving || props.live);
  }

  function closeSelection() {
    const target = binding.current;
    binding.current = undefined;
    inspecting.current = undefined;
    if (target && !sent.current) void dismissDirectory(target).catch(() => undefined);
    setSelected([]);
    setSource("");
    setPurpose("");
    setPage(undefined);
    setConsent(new Map());
    setOne(false);
    setOffer(undefined);
  }

  function discard(reason: Notice = "dismissed") {
    if (!mounted.current || (reason === "dismissed" && sent.current)) return;
    serial.current++;
    closeSelection();
    pending.current = undefined;
    setBusy(undefined);
    if (sent.current) setHistory(undefined);
    setNotice(sent.current ? "unknown" : reason);
    setFocus(sent.current ? "refresh" : "open");
    sent.current = undefined;
  }

  useLayoutEffect(() => {
    mounted.current = true;
    let unavailable = false;
    const clearStale = () => {
      if (authorized()) {
        unavailable = false;
        return;
      }
      if (unavailable || !mounted.current) return;
      unavailable = true;
      setOwnerVersion(++owner.current);
      serial.current++;
      closeSelection();
      setHistory(undefined);
      // Do not expose a second start/withdrawal while an IPC may still
      // complete. Its response cannot restore receipts or drive a poll.
      if (!sent.current) {
        pending.current = undefined;
        setBusy(undefined);
      }
      setNotice(sent.current ? "unknown" : "owner");
      setFocus("refresh");
    };
    const stopFleet = fleet.subscribe(clearStale);
    const stopVault = vault.subscribe(clearStale);
    document.addEventListener("visibilitychange", clearStale);
    clearStale();
    return () => {
      stopFleet();
      stopVault();
      document.removeEventListener("visibilitychange", clearStale);
      mounted.current = false;
      serial.current++;
      const target = binding.current;
      if (target && !sent.current) void dismissDirectory(target).catch(() => undefined);
      binding.current = undefined;
    };
  }, []);

  useLayoutEffect(() => {
    if (expired && offer && !sent.current) discard("changed");
  }, [expired, offer]);

  // Page audits do not rotate the subscription or imply a collected name.
  // Resolve a lost command only through an explicit owner readback.
  useEffect(() => {
    if (busy || page || (history && !open) || (!history && notice)) return;
    let stopped = false;
    const id = serial.current;
    async function poll() {
      if (!current(id)) return;
      try {
        const rows = await directoryHistory(audience());
        if (!stopped && current(id)) setHistory(rows);
      } catch {
        if (!stopped && current(id)) {
          setNotice("lost");
          setHistory(undefined);
        }
      }
    }
    const timer = history ? window.setTimeout(() => void poll(), 1500) : undefined;
    if (!history) void poll();
    return () => { stopped = true; window.clearTimeout(timer); };
  }, [busy, page, history, notice]);

  useEffect(() => {
    const target = binding.current;
    if (!target || !offer || busy || expired) return;
    const id = serial.current;
    let stopped = false;
    let timer: number;
    const inspect = async () => {
      if (stopped || !current(id, true)) return;
      const operation = reviewDirectory(target, selected, offer);
      inspecting.current = operation;
      try {
        await operation;
        if (!stopped && current(id, true)) timer = window.setTimeout(() => void inspect(), 2000);
      } catch {
        if (!stopped && current(id)) discard("changed");
      } finally {
        if (inspecting.current === operation) inspecting.current = undefined;
      }
    };
    timer = window.setTimeout(() => void inspect(), 2000);
    return () => { stopped = true; window.clearTimeout(timer); };
  }, [busy, expired, offer, selected]);

  function update(next: DirectoryTarget[]) {
    if (pending.current || !page || offer || !current(serial.current, true) || !matchesSelection(next, 0)) return;
    setSource("");
    setPurpose("");
    setSelected(next);
    setFocus(next.length === maxProfiles ? "preview" : "source");
  }

  async function perform(kind: Action) {
    const requesting = kind !== "withdraw" && kind !== "refresh";
    if (pending.current || !current(serial.current, requesting) || (requesting && (!history || open))) return;
    if (kind === "withdraw" && (!open || open.state === "cancelling" || props.readOnly)) return;
    if (kind === "preview" && (!page || offer || !matchesSelection(selected, 2))) return;
    if (kind === "start" && (!offer || !complete)) return;
    if (kind === "list" && !binding.current) binding.current = audience();
    const target = binding.current;
    if (requesting && !target) return;
    const id = ++serial.current;
    pending.current = kind;
    sent.current = undefined;
    setBusy(kind);
    setNotice(undefined);
    try {
      if (inspecting.current) await inspecting.current;
      if (!current(id, requesting)) return;
      if (target && (kind === "list" || kind === "older")) {
        const after = kind === "older" ? page?.items.at(-1) : undefined;
        if (offer || (kind === "older" && (!after || !page?.more))) throw new Error();
        const rows = await directoryPage(target, selected, after);
        if (!current(id, true)) return;
        setPage(rows);
        setSource("");
        setPurpose("");
        setFocus(full ? "preview" : "source");
        return;
      }
      if (target && kind === "preview") {
        const view = await reviewDirectory(target, selected);
        if (!current(id, true)) {
          void dismissDirectory(target, view.review).catch(() => undefined);
          return;
        }
        setOffer(view);
        setFocus("dismiss");
        return;
      }
      let started: { operationId: string; expiresAtMs: number } | undefined;
      let withdrawal: "revoked" | "cancelling" | undefined;
      const control = audience();
      if (kind === "start" && offer && target) {
        await reviewDirectory(target, selected, offer);
        if (!current(id, true)) return;
        started = await authorizeDirectory(target, selected, offer, consent, one,
          () => current(id, true), () => { sent.current = id; });
      } else if (kind === "withdraw" && open) {
        sent.current = id;
        withdrawal = await revokeDirectory(control, open.operationId);
      }
      if (!current(id)) return;
      const rows = await directoryHistory(control);
      if (!current(id)) return;
      if (started) {
        const record = rows.find((r) => r.operationId === started.operationId);
        if (!record || record.dispatchId !== control.dispatchId || record.expiresAtMs !== started.expiresAtMs
          || history?.some((r) => r.operationId === started.operationId)) throw new Error();
      }
      if (withdrawal && open) {
        const result = rows.find((r) => r.operationId === open.operationId);
        if (!result || result.dispatchId !== control.dispatchId || result.startedAtMs !== open.startedAtMs
          || result.expiresAtMs !== open.expiresAtMs || result.updatedAtMs < open.updatedAtMs
          || (withdrawal === "revoked" ? result.state !== "revoked"
            : !["cancelling", "cancelled", "revoked"].includes(result.state))) throw new Error();
      }
      closeSelection();
      setHistory(rows);
      setFocus("refresh");
    } catch {
      if (!current(id)) return;
      const uncertain = sent.current;
      closeSelection();
      if (uncertain || kind === "refresh") setHistory(undefined);
      setNotice(uncertain ? "unknown" : kind === "refresh" ? "lost" : kind === "list" ? "failed" : "changed");
      setFocus(uncertain || kind === "refresh" ? "refresh" : "open");
    } finally {
      if (mounted.current && (id === serial.current || id === sent.current)) {
        sent.current = undefined;
        pending.current = undefined;
        setBusy(undefined);
      }
    }
  }

  return {
    history, open, busy, notice, page, offer, selected, source, purpose, canAdd, full, expired,
    focus, consent, one, complete, setOne, setSource, setPurpose, setFocus, discard, perform,
    add() { if (canAdd && addition) update([...selected, addition]); },
    remove(id: string) { update(selected.filter((item) => item.source.operationId !== id)); },
    approve(id: string, role: Purpose, checked: boolean) {
      if (pending.current || !current(serial.current, true) || !offer || expired) return;
      const next = new Map(consent);
      if (checked) next.set(id, role);
      else next.delete(id);
      setConsent(next);
    },
  };
}
