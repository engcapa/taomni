import { useEffect, useRef, useState } from "react";
import { useLocale, useT } from "../../../lib/i18n";
import {
  security, securityError, type Decision, type Invitation, type Pending, type Store,
} from "../../../lib/storageSecurity";
import { requireVaultUnlock } from "../../../stores/vaultStore";
import { Button } from "../../ui/Button";
import { DevicePairingQr, DevicePairingScanner } from "./DevicePairingQr";
import { SecurityDialog } from "./SecurityDialog";
import type { Task } from "./StoragePanel";

interface Props {
  store: Store;
  connection: string;
  parent: string;
  disabled: boolean;
  refresh: () => void;
  run: Task;
}

type Prompt =
  | { op: "request"; receiver: string }
  | { op: "receive"; target: Pending }
  | { op: "approve" | "reject"; target: Invitation };

type Inbox = { incoming: Invitation[]; decisions: Decision[] };

function resultKey(state: string) {
  switch (state) {
    case "approved": case "joined": case "rejected": case "cancelled": case "expired": case "waiting":
      return "centralStorage.pairState_" + state;
    default: return "centralStorage.PAIR_CLOSED";
  }
}

function Details({ target }: { target: Pending | Invitation }) {
  const t = useT();
  const { locale } = useLocale();
  const date = (ms: number) => new Date(ms).toLocaleString(locale);
  return <div className="min-w-0 space-y-1 break-words">
    {"name" in target && <>
      <p><strong><bdi>{target.name}</bdi></strong> · <bdi>{target.platform}</bdi></p>
      <p>{t("centralStorage.pairCreated", { date: date(target.created) })}</p>
    </>}
    <p>{t("centralStorage.pairExpires", { date: date(target.expires) })}</p>
    <p className="break-all">{t("centralStorage.pairApprover")} · <bdi>{target.receiver}</bdi></p>
    <p>{t("centralStorage.pairScope")}</p>
    <p>{t("centralStorage.pairCheck")}</p>
    <strong data-testid="storage-pair-check" className="taomni-mono block break-all text-ui-body" dir="ltr">
      {target.check}
    </strong>
  </div>;
}

export function DevicePairing(props: Props) {
  const { store, parent, connection } = props;
  // A changed store, recipient or key generation invalidates all comparisons.
  const key = JSON.stringify([connection, parent, store.id, store.generation, store.device,
    store.bound, store.pending?.request, store.pending?.check, store.pending?.installing, store.devices]);
  return <PairingSession key={key} {...props} />;
}

function PairingSession({ store, connection, parent, disabled, refresh, run }: Props) {
  const t = useT();
  const { id, devices, bound } = store;
  const [receiver, setReceiver] = useState(devices.length === 1 ? devices[0] : "");
  const [pending, setPending] = useState<Pending | null>(store.pending ?? null);
  const [inbox, setInbox] = useState<Inbox>();
  const [selection, setSelection] = useState("");
  const [compared, setCompared] = useState<"manual" | "scan">();
  const [scanning, setScanning] = useState(false);
  const [masked, setMasked] = useState(false);
  const [prompt, setPrompt] = useState<Prompt>();
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const [status, setStatus] = useState("");
  const [now, setNow] = useState(Date.now);
  const trigger = useRef<HTMLElement | null>(null);
  const active = useRef(false);
  const lock = useRef(false);
  const blocked = disabled || !!busy;
  const selected = inbox?.incoming.find((item) => item.request === selection);
  const target = bound ? selected : pending;
  // An accepted, locally persisted grant only needs its receipt uploaded.
  // The approval deadline still applies to every uninstalled request.
  const installing = !bound && pending?.installing === true;
  const expired = !!target && !installing && target.expires <= now;
  const until = installing ? undefined : target?.expires;

  useEffect(() => {
    active.current = true;
    function protect() {
      setCompared(undefined);
      setMasked(true);
      if (!lock.current) setPrompt(undefined);
    }
    function hidden() { if (document.hidden) protect(); }
    window.addEventListener("blur", protect);
    document.addEventListener("visibilitychange", hidden);
    return () => {
      active.current = false;
      window.removeEventListener("blur", protect);
      document.removeEventListener("visibilitychange", hidden);
    };
  }, []);

  useEffect(() => {
    if (!until) return;
    const timeout = window.setTimeout(() => {
      setNow(Date.now());
      setCompared(undefined);
      if (!lock.current) setPrompt(undefined);
    }, Math.max(0, until - Date.now()));
    return () => window.clearTimeout(timeout);
  }, [until]);

  function ask(next: Prompt, button: HTMLElement) {
    trigger.current = button;
    setError("");
    setPrompt(next);
  }

  async function perform(op: string, work: () => Promise<void>) {
    if (blocked || lock.current) return;
    lock.current = true;
    setBusy(op);
    setError("");
    setStatus("");
    try {
      await run(async () => {
        try {
          await work();
          if (active.current) setPrompt(undefined);
        } catch (reason) {
          if (!active.current) return;
          if (reason === "VAULT_LOCKED") requireVaultUnlock();
          else setError(securityError(t, reason));
        }
      });
    } finally {
      lock.current = false;
      if (active.current) setBusy("");
    }
  }

  function loadInbox() {
    setCompared(undefined);
    setMasked(false);
    void perform("requests", async () => {
      const result = await security(connection, { op: "requests", id });
      if (!active.current) return;
      setInbox(result);
      setSelection(result.incoming.find((item) => item.request === selection)?.request
        ?? result.incoming[0]?.request ?? "");
      setNow(Date.now());
    });
  }

  function cancelRequest(request: string) {
    void perform("cancelRequest", async () => {
      const result = await security(connection, { op: "cancelRequest", id, parent, request });
      if (!active.current) return;
      setPending(null);
      setStatus(result.state);
    });
  }

  async function submit({ name, password }: { name: string; password: string }) {
    if (!prompt) return;
    let joined = false;
    await perform(prompt.op, async () => {
      if (prompt.op === "request") {
        const result = await security(connection, {
          op: "request", id, parent, receiver: prompt.receiver, name, password,
        });
        if (!active.current) return;
        setPending(result);
        setNow(Date.now());
        setStatus("waiting");
        return;
      }
      const { request, check, expires } = prompt.target;
      if (!installing && Date.now() >= expires) throw new Error("PAIR_EXPIRED");
      if (prompt.op === "receive") {
        const result = await security(connection, { op: "receive", id, parent, request, check, password });
        if (!active.current) return;
        setStatus(result.state);
        joined = result.state === "joined";
        if (["joined", "expired", "cancelled", "rejected"].includes(result.state)) setPending(null);
        return;
      }
      const approve = prompt.op === "approve";
      if (approve && (scanning || !compared || masked || prompt.target !== selected)) throw new Error("PAIR_MISMATCH");
      const { state } = await security(connection, { op: "decide", id, request, check, approve, password });
      if (!active.current || !inbox) return;
      const incoming = inbox.incoming.filter((item) => item.request !== request);
      const decisions = inbox.decisions.filter((item) => item.request !== request);
      setInbox({ incoming, decisions: [{ request, state }, ...decisions] });
      setSelection(incoming[0]?.request ?? "");
      setCompared(undefined);
    });
    if (joined && active.current) refresh();
  }

  const canRequest = !pending || expired;
  return <div data-testid="storage-pair" className="space-y-2 text-ui-small" aria-busy={!!busy}>
    {!bound && canRequest && status !== "joined" && <div className="space-y-2">
      <label className="block">{t("centralStorage.pairApprover")} *
        <select className="taomni-input w-full" data-testid="storage-pair-receiver"
          required aria-required="true" disabled={blocked || !devices.length} value={receiver}
          onChange={(event) => setReceiver(event.target.value)}>
          {!receiver && <option value="">{t("centralStorage.pairChoose")}</option>}
          {devices.map((device) => <option key={device} value={device}>{device}</option>)}
        </select>
      </label>
      {!devices.length && <p>{t("centralStorage.pairNone")}</p>}
      <Button data-testid="storage-pair-request" disabled={blocked || !receiver}
        onClick={(event) => {
          setMasked(false);
          ask({ op: "request", receiver }, event.currentTarget);
        }}>{t("centralStorage.pairRequest")}</Button>
    </div>}
    {bound && <>
      {store.device && <p className="break-all">{t("centralStorage.pairSelf")} · <bdi>{store.device}</bdi></p>}
      <Button data-testid="storage-pair-requests" busy={busy === "requests"} disabled={blocked}
        onClick={loadInbox}>{t("centralStorage.pairRequests")}</Button>
      {inbox && !inbox.incoming.length && <p role="status">{t("centralStorage.pairEmpty")}</p>}
      {inbox && inbox.incoming.length > 1 && <label className="block">{t("centralStorage.pairIncoming")}
        <select data-testid="storage-pair-select" className="taomni-input w-full" disabled={blocked}
          value={selection} onChange={(event) => {
            setSelection(event.target.value);
            setCompared(undefined);
            setError("");
            setNow(Date.now());
          }}>
          {inbox.incoming.map((item) => <option key={item.request} value={item.request}>
            {item.name} · {item.request.slice(-8)}
          </option>)}
        </select>
      </label>}
      {inbox?.decisions.map((decision) => <p role="status" key={decision.request} data-testid="storage-pair-decision">
        {decision.request.slice(-8)} · {t(resultKey(decision.state))}
      </p>)}
    </>}
    {target && expired && <p role="status">{t("centralStorage.PAIR_EXPIRED")}</p>}
    {target && !expired && masked && <Button data-testid="storage-pair-show" disabled={blocked}
      onClick={() => setMasked(false)}>{t("centralStorage.pairShow")}</Button>}
    {!bound && pending && !expired && <>
      {installing && <p role="status">{t("centralStorage.pairInstalled")}</p>}
      {!installing && !masked && !prompt && <div className="flex flex-wrap gap-3">
        <DevicePairingQr key={pending.request} challenge={pending} />
        <div className="min-w-0 flex-1 space-y-1">
          <Details target={pending} />
          <p>{t("centralStorage.pairWait")}</p>
        </div>
      </div>}
      <div className="flex flex-wrap gap-2">
        {!installing && <Button data-testid="storage-pair-cancel-request" busy={busy === "cancelRequest"} disabled={blocked}
          onClick={() => cancelRequest(pending.request)}>{t("centralStorage.pairCancel")}</Button>}
        <Button data-testid="storage-pair-receive" disabled={blocked || masked}
          onClick={(event) => ask({ op: "receive", target: pending }, event.currentTarget)}>
          {t(installing ? "centralStorage.pairResend" : "centralStorage.pairReceive")}
        </Button>
      </div>
    </>}
    {bound && selected && !expired && <div hidden={masked} className="space-y-2">
      {!masked && !prompt && <Details target={selected} />}
      <p>{t("centralStorage.pairCompare")}</p>
      <DevicePairingScanner key={selected.request + selected.check} challenge={selected}
        disabled={blocked || !!prompt} onScanning={setScanning} onCompare={(match) => {
          if (match) setMasked(false);
          setCompared(match ? "scan" : undefined);
        }} />
      {compared === "scan" ? <p role="status" data-testid="storage-pair-match">{t("centralStorage.pairMatched")}</p>
        : <label className="flex min-h-6 items-center gap-2">
          <input type="checkbox" className="taomni-checkbox" data-testid="storage-pair-compared"
            disabled={blocked || scanning} checked={compared === "manual"}
            onChange={(event) => setCompared(event.target.checked ? "manual" : undefined)} />
          {t("centralStorage.pairCompared")}
        </label>}
      <div className="flex flex-wrap gap-2">
        <Button data-testid="storage-pair-reject" disabled={blocked}
          onClick={(event) => ask({ op: "reject", target: selected }, event.currentTarget)}>
          {t("centralStorage.pairReject")}
        </Button>
        <Button data-testid="storage-pair-approve" disabled={blocked || scanning || !compared}
          onClick={(event) => ask({ op: "approve", target: selected }, event.currentTarget)}>
          {t("centralStorage.pairApprove")}
        </Button>
      </div>
    </div>}
    {status && !expired && <p data-testid="storage-pair-status" role="status">{t(resultKey(status))}</p>}
    {!prompt && error && <p role="alert" data-testid="storage-pair-error">{error}</p>}
    {prompt && <SecurityDialog title={t(installing ? "centralStorage.pairReceipt" : "centralStorage.pairAction_" + prompt.op)}
      submitLabel={t(installing ? "centralStorage.pairReceipt" : "centralStorage.pairAction_" + prompt.op)} prefix="storage-pair"
      error={error} busy={blocked} name={prompt.op === "request"} danger={prompt.op === "reject"}
      onCancel={() => { if (!lock.current) { setPrompt(undefined); setError(""); } }}
      onSubmit={submit} returnFocus={trigger.current}>
      {prompt.op === "request" && <>
        <p className="break-all">{t("centralStorage.pairApprover")} · <bdi>{prompt.receiver}</bdi></p>
        <p>{t("centralStorage.pairScope")}</p>
      </>}
      {installing && <p>{t("centralStorage.pairInstalled")}</p>}
      {!installing && "target" in prompt && !masked && <Details target={prompt.target} />}
    </SecurityDialog>}
  </div>;
}
