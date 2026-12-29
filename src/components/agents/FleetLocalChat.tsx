import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import {
  availableModels, cancelChat, chatHistory, chatOpen, chatStates, decideChat, publicQuestion, reviewPrompt,
  type ChatOffer, type ChatRecord,
} from "../../lib/orchestration/localChat";
import { canApproveLocal, chat } from "../../lib/orchestration/localPlan";
import type { ModelPin } from "../../lib/orchestration/modelArtifacts";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { CopyErrorDetails } from "../ui/Toast";
import { useDeadline } from "./FleetApproval";

type Props = { generation: string; epoch: number; task: OrchestrationTask; readOnly: boolean };
type Step = "load" | "review" | "confirm" | "dismiss" | "stop";
type Notice = "offlineDismissed" | "offlineExpired" | "offlineStale";

export function FleetLocalChat({ generation, epoch, task, readOnly }: Props) {
  const t = useT();
  const [models, setModels] = useState<ModelPin[]>();
  const [selected, setSelected] = useState("");
  const [draft, setDraft] = useState("");
  const [rows, setRows] = useState<ChatRecord[]>();
  const [offer, setOffer] = useState<ChatOffer>();
  const [consent, setConsent] = useState(false);
  const [busy, setBusy] = useState<Step>();
  const [notice, setNotice] = useState<Notice>();
  const binding = { generation, taskId: task.id, dispatchId: task.activeDispatchId ?? null };
  const live = !readOnly && !!binding.dispatchId && task.state === "running" && task.dispatchState === "active";
  const operation = rows?.find((r) => r.dispatchId === binding.dispatchId && chatOpen(r));
  const model = models?.find((m) => m.id === selected);
  const expired = useDeadline(offer?.expiresAtMs);
  const sequence = useRef(0);
  const pending = useRef(false);
  const mounted = useRef(false);
  const review = useRef<ChatOffer | undefined>(undefined);
  const discard = useRef<HTMLButtonElement>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const question = useRef<HTMLTextAreaElement>(null);
  const focus = useRef<"question" | "discard" | "refresh" | null>(null);

  function current(ticket: number, starting = false) {
    const auth = vault.getState();
    const app = fleet.getState();
    const exact = app.tasks.find((item) => item.id === task.id);
    return mounted.current && sequence.current === ticket && auth.securityEpoch === epoch
      && auth.state === "unlocked" && !auth.transitionPending && !auth.requiresUnlock
      && app.connected && app.windowLabel === "main" && app.generation === generation
      && exact && !exact.planOnly && exact.revision === task.revision && exact.agentId === task.agentId
      && exact.runId === task.runId && exact.activeDispatchId === task.activeDispatchId
      && exact.requestedScope?.includes(chat) && (!starting || (live && exact.state === "running"
        && exact.dispatchState === "active" && canApproveLocal(exact, app.capabilities, chat)
        && app.runs.some((run) => run.id === task.runId && run.state === "active")));
  }

  function retire() {
    const old = review.current;
    review.current = undefined;
    if (old) void decideChat(binding, old, false).catch(() => {});
  }

  function clear() {
    setConsent(false);
    setDraft("");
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
    setNotice("offlineExpired");
    focus.current = "question";
  }, [offer, expired, busy]);

  useLayoutEffect(() => {
    if (busy || !focus.current) return;
    const next = focus.current === "discard" ? discard.current : focus.current === "question" ? question.current : null;
    focus.current = null;
    (next ?? refresh.current)?.focus({ preventScroll: true });
  }, [busy, offer, rows, notice]);

  async function update(ticket: number, reload: boolean, started?: string) {
    const history = await chatHistory(binding);
    if (!current(ticket)) return;
    if (started && !history.some((item) => item.dispatchId === binding.dispatchId && item.operationId === started)) {
      throw new Error();
    }
    setRows(history);
    if (reload && current(ticket, true)) {
      const files = await availableModels(binding);
      if (!current(ticket, true)) return;
      setModels(files);
      setSelected((id) => files.some((m) => m.id === id) ? id : "");
    }
  }

  async function act(step: Step) {
    const starting = step === "confirm" || step === "review";
    if (pending.current || !current(sequence.current, starting)) return;
    if (starting && (!rows || operation || !model || !publicQuestion(draft) || notice === "offlineStale")) return;
    if (step === "confirm" && (!consent || !offer || expired || model?.id !== offer.target.model.id)) return;
    const ticket = ++sequence.current;
    pending.current = true;
    setBusy(step);
    setNotice(undefined);
    try {
      if (step === "review" && model) {
        const reply = await reviewPrompt(binding, model, draft);
        if (!current(ticket, true)) {
          void decideChat(binding, reply, false).catch(() => {});
          return;
        }
        review.current = reply;
        setOffer(reply);
        setConsent(false);
        focus.current = "discard";
        return;
      }
      let started: string | undefined;
      if (step === "stop" && operation) await cancelChat(binding, operation.operationId);
      if (offer && (step === "dismiss" || step === "confirm")) {
        review.current = undefined;
        clear();
        started = await decideChat(binding, offer, step === "confirm");
        if (!current(ticket)) return;
        if (!started) setNotice("offlineDismissed");
      }
      if (!current(ticket)) return;
      if (step !== "load") focus.current = started || step === "stop" ? "refresh" : "question";
      await update(ticket, step === "load", started);
    } catch {
      if (current(ticket)) {
        retire();
        clear();
        setNotice("offlineStale");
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
    if (!operation || busy || offer || notice === "offlineStale") return;
    const ticket = sequence.current;
    const timer = window.setTimeout(() => {
      if (!current(ticket) || pending.current) return;
      void update(ticket, false).catch(() => { if (current(ticket)) setNotice("offlineStale"); });
    }, 1500);
    return () => window.clearTimeout(timer);
  }, [operation, busy, offer, notice]);

  return <fieldset className="min-w-0 space-y-2 rounded border border-[var(--taomni-card-border)] p-3 text-xs"
    data-testid="fleet-chat-panel" onKeyDown={(e) => {
      if (offer && e.key === "Escape" && !e.repeat && !e.nativeEvent.isComposing && e.keyCode !== 229) {
        e.preventDefault();
        e.stopPropagation();
        void act("dismiss");
      }
    }}>
    <legend className="font-medium">{t("orchestration.offlineChat")}</legend>
    <p>{t("orchestration.offlineHelp")}</p>
    <div className="flex flex-wrap gap-2">
      <Button ref={refresh} data-testid="fleet-chat-refresh" busy={busy === "load"} disabled={!!busy || !!offer}
        onClick={() => void act("load")}>{t("orchestration.offlineRefresh")}</Button>
      {operation && <Button data-testid="fleet-chat-stop" busy={busy === "stop"}
        disabled={!!busy || operation.state === "cancelling"} onClick={() => void act("stop")}>
        {t("orchestration.offlineStop")}
      </Button>}
    </div>
    {notice && <div data-testid="fleet-chat-notice" role={notice === "offlineStale" ? "alert" : "status"}>
      {t(`orchestration.${notice}`)}
      {notice === "offlineStale" && <CopyErrorDetails message={t("orchestration.offlineStale")} />}
    </div>}
    {live && !operation && rows && models && (models.length ? <>
      <label className="block">{t("orchestration.offlineModel")}
        <select className="taomni-input w-full" data-testid="fleet-chat-model" disabled={!!offer || !!busy}
          value={selected} onChange={(e) => { setSelected(e.target.value); setDraft(""); }}>
          <option value="">{t("orchestration.offlineChoose")}</option>
          {models.map((m) => <option value={m.id} key={m.id}>{m.filename}</option>)}
        </select>
      </label>
      <label className="block">{t("orchestration.offlinePrompt")}
        <textarea value={draft} ref={question} rows={3} maxLength={768} disabled={!!busy || !model}
          readOnly={!!offer} spellCheck={false} autoComplete="off" className="taomni-input w-full"
          data-testid="fleet-chat-text" onChange={(e) => setDraft(e.target.value)} />
      </label>
      <p data-testid="fleet-chat-limit">{t("orchestration.offlineLimit", { bytes: new TextEncoder().encode(draft).length })}</p>
      {!!draft && !publicQuestion(draft) && <p role="alert">{t("orchestration.offlineInvalid")}</p>}
      {!offer ? <Button data-testid="fleet-chat-review" busy={busy === "review"}
        disabled={!model || !!busy || !publicQuestion(draft) || notice === "offlineStale"} onClick={() => void act("review")}>
        {t("orchestration.offlineReview")}
      </Button> : <>
        <div className="select-text space-y-1 break-all" data-testid="fleet-chat-binding">
          <p>{t("orchestration.offlineBinding", { task: task.id, dispatch: binding.dispatchId ?? "" })}</p>
          <p>{offer.target.model.filename} · {t("orchestration.offlineFile", { digest: offer.target.model.sha256 })}</p>
          <p>{t("orchestration.offlineText", { digest: offer.target.promptSha256 })}</p>
          <p>{t("orchestration.offlineVersion", { version: offer.target.version, digest: offer.target.cliSha256 })}</p>
          <p>{t("orchestration.offlineExpiry", { time: new Date(offer.expiresAtMs).toLocaleTimeString() })}</p>
        </div>
        <label className="flex min-h-6 items-start gap-2">
          <input type="checkbox" className="taomni-checkbox" data-testid="fleet-chat-consent"
            checked={consent} disabled={!!busy || expired} onChange={(e) => setConsent(e.target.checked)} />
          {t("orchestration.offlineConsent")}
        </label>
        <div className="flex flex-wrap gap-2">
          <Button ref={discard} data-testid="fleet-chat-discard" disabled={!!busy}
            onClick={() => void act("dismiss")}>{t("orchestration.offlineBack")}</Button>
          <Button variant="primary" data-testid="fleet-chat-confirm" disabled={!consent || expired || !!busy}
            onClick={() => void act("confirm")}>{t("orchestration.offlineStart")}</Button>
        </div>
      </>}
    </> : <p data-testid="fleet-chat-empty">{t("orchestration.offlineNoFiles")}</p>)}
    {rows && <ul className="max-h-40 space-y-1 overflow-auto" data-testid="fleet-chat-history"
      aria-label={t("orchestration.offlineHistory")} aria-live="polite">
      {!rows.length && <li>{t("orchestration.offlineEmpty")}</li>}
      {rows.map((r) => <li className="break-all" key={r.operationId}>
        {new Date(r.startedAtMs).toLocaleString()} · {r.operationId} · {t(chatStates[r.state])}
      </li>)}
    </ul>}
  </fieldset>;
}
