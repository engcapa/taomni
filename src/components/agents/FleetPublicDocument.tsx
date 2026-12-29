import { useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import {
  availablePages, decideDocument, documentHistory, documentStates, matchesRoute, reviewPage, withdrawDocument,
  type PublicPage,
} from "../../lib/orchestration/documentSession";
import { documentOutline } from "../../lib/orchestration/localPlan";
import { validModelRoute, type ModelRoute } from "../../lib/orchestration/modelReview";
import { AcpProxyFields } from "../settings/AcpProxyFields";
import { Button } from "../ui/Button";
import { CopyErrorDetails } from "../ui/Toast";
import { usePublicReview, type PublicTask } from "./usePublicReview";

const notices = {
  expired: "orchestration.webExpired", stale: "orchestration.webStale", dismissed: "orchestration.webDismissed",
} as const;

export function FleetPublicDocument(props: PublicTask) {
  const t = useT();
  const field = useRef<HTMLSelectElement>(null);
  const [pages, setPages] = useState<PublicPage[]>();
  const [selected, setSelected] = useState("");
  const [route, setRoute] = useState<ModelRoute>({ mode: "settings" });
  const page = pages?.find((entry) => entry.id === selected);
  const valid = !!page && validModelRoute(route);
  const { live, binding, rows, operation, busy, expired, offer, notice, consent, setConsent, act, discard, refresh } =
    usePublicReview(props, {
      action: documentOutline, field, canReview: valid,
      matches: (expected) => page?.id === expected.target.page.id && matchesRoute(route, expected.route),
      load: availablePages, onLoad(data) {
        setPages(data.pages);
        setRoute(data.route);
        setSelected("");
      },
      history: documentHistory, stop: withdrawDocument, decide: decideDocument,
      prepare: (target) => page ? reviewPage(target, page, route) : Promise.reject(new Error()),
      clearDraft: () => setSelected(""),
    });

  return <fieldset className="min-w-0 space-y-2 rounded border border-[var(--taomni-card-border)] p-3 text-xs"
    data-testid="fleet-web-panel" onKeyDown={(e) => {
      if (!offer || busy || e.key !== "Escape" || e.repeat || e.nativeEvent.isComposing || e.keyCode === 229) return;
      e.preventDefault();
      e.stopPropagation();
      void act("dismiss");
    }}>
    <legend className="font-medium">{t("orchestration.webOutline")}</legend>
    <p>{t("orchestration.webHelp")}</p>
    <div className="flex flex-wrap gap-2">
      <Button ref={refresh} data-testid="fleet-web-refresh" busy={busy === "load"} disabled={!!busy || !!offer}
        onClick={() => void act("load")}>{t("orchestration.offlineRefresh")}</Button>
      {operation && <Button data-testid="fleet-web-stop" busy={busy === "stop"}
        disabled={!!busy || operation.state === "cancelling"} onClick={() => void act("stop")}>
        {t("orchestration.offlineStop")}
      </Button>}
    </div>
    {notice && <div role={notice === "stale" ? "alert" : "status"} data-testid="fleet-web-notice">
      {t(notices[notice])}
      {notice === "stale" && <CopyErrorDetails message={t(notices.stale)} />}
    </div>}
    {live && !operation && rows && pages && <>
      <label className="block">{t("orchestration.webPage")}
        <select data-testid="fleet-web-page" ref={field} className="taomni-input w-full"
          disabled={!!busy || !!offer} value={selected} onChange={(e) => setSelected(e.target.value)}>
          <option value="">{t("orchestration.webChoose")}</option>
          {pages.map((p) => <option key={p.id} value={p.id}>{p.heading}</option>)}
        </select>
      </label>
      {page && <p className="select-text break-all" dir="ltr" data-testid="fleet-web-url">{page.url}</p>}
      {!offer ? <>
        <p>{t("orchestration.webRoute")}</p>
        <fieldset disabled={!!busy} className="min-w-0" aria-label={t("aiSettings.codexProxyTitle")}>
          <AcpProxyFields includeSession={false} testIdPrefix="fleet-web-route"
            mode={route.mode === "custom" ? "manual" : route.mode === "direct" ? "direct" : "app"}
            proxyUrl={route.mode === "custom" ? route.url : ""}
            onChange={(patch) => {
              if (patch.proxy_mode === "app") setRoute({ mode: "settings" });
              else if (patch.proxy_mode === "direct") setRoute({ mode: "direct" });
              else setRoute({ mode: "custom", url: patch.proxy_url ?? "" });
            }} />
        </fieldset>
        {!validModelRoute(route) && <p role="alert">{t("orchestration.modelProxyInvalid")}</p>}
        <Button data-testid="fleet-web-review" busy={busy === "review"}
          disabled={!!busy || !valid || notice === "stale"} onClick={() => void act("review")}>
          {t("orchestration.webReview")}
        </Button>
      </> : <>
        <div className="select-text space-y-1 break-all" data-testid="fleet-web-binding">
          <p>{t("orchestration.offlineBinding", { task: props.task.id, dispatch: binding.dispatchId ?? "" })}</p>
          <p>{offer.route.mode === "custom" ? offer.route.url :
            t(offer.route.mode === "settings" ? "aiSettings.acpProxyApp" : "aiSettings.acpProxyDirect")}</p>
          <p>{t("orchestration.webLimit")}</p>
          <p>{t("orchestration.offlineVersion", { version: offer.target.version, digest: offer.target.cliSha256 })}</p>
          <p>{t("orchestration.webTime", { time: new Date(offer.expiresAtMs).toLocaleTimeString() })}</p>
        </div>
        <label className="flex min-h-6 items-start gap-2">
          <input type="checkbox" className="taomni-checkbox" data-testid="fleet-web-consent"
            checked={consent} disabled={!!busy || expired} onChange={(e) => setConsent(e.target.checked)} />
          {t("orchestration.webConsent")}
        </label>
        <div className="flex flex-wrap gap-2">
          <Button ref={discard} data-testid="fleet-web-discard" disabled={!!busy}
            onClick={() => void act("dismiss")}>{t("orchestration.offlineBack")}</Button>
          <Button data-testid="fleet-web-confirm" variant="primary" disabled={!!busy || !consent || expired}
            onClick={() => void act("confirm")}>{t("orchestration.webStart")}</Button>
        </div>
      </>}
    </>}
    {rows && <ul className="max-h-40 space-y-1 overflow-auto" data-testid="fleet-web-history"
      aria-live="polite" aria-label={t("orchestration.webHistory")}>
      {!rows.length && <li>{t("orchestration.webEmpty")}</li>}
      {rows.map((row) => <li key={row.operationId} className="break-all">
        {new Date(row.startedAtMs).toLocaleString()} · {row.operationId} · {t(documentStates[row.state])}
      </li>)}
    </ul>}
  </fieldset>;
}
