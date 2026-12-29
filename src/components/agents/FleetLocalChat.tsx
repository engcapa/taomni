import { useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import {
  availableModels, cancelChat, chatHistory, chatStates, decideChat, publicQuestion, reviewPrompt,
} from "../../lib/orchestration/localChat";
import { chat } from "../../lib/orchestration/localPlan";
import type { ModelPin } from "../../lib/orchestration/modelArtifacts";
import { Button } from "../ui/Button";
import { CopyErrorDetails } from "../ui/Toast";
import { usePublicReview, type PublicTask } from "./usePublicReview";

export function FleetLocalChat(props: PublicTask) {
  const { task } = props;
  const t = useT();
  const [models, setModels] = useState<ModelPin[]>();
  const [selected, setSelected] = useState("");
  const [draft, setDraft] = useState("");
  const model = models?.find((m) => m.id === selected);
  const question = useRef<HTMLTextAreaElement>(null);
  const { live, binding, rows, operation, busy, expired, offer, notice: issue, consent, setConsent, act, discard, refresh } =
    usePublicReview(props, {
      action: chat, field: question, canReview: !!model && publicQuestion(draft),
      matches: (item) => model?.id === item.target.model.id,
      load: availableModels, onLoad(files) {
        setModels(files);
        setSelected((id) => files.some((m) => m.id === id) ? id : "");
      },
      history: chatHistory,
      prepare: (target) => model ? reviewPrompt(target, model, draft) : Promise.reject(new Error()),
      decide: decideChat, stop: cancelChat, clearDraft: () => setDraft(""),
    });
  const notice = issue && ({ stale: "offlineStale", expired: "offlineExpired", dismissed: "offlineDismissed" } as const)[issue];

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
