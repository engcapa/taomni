import { useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import {
  availablePages, chapterDirection, decideDocument, documentHistory, documentStates, matchesRoute, reviewPage, withdrawDocument,
  type PublicPage,
} from "../../lib/orchestration/documentSession";
import { documentOutline, followChapter } from "../../lib/orchestration/localPlan";
import { validModelRoute, type ModelRoute } from "../../lib/orchestration/modelReview";
import { AcpProxyFields } from "../settings/AcpProxyFields";
import { Button } from "../ui/Button";
import { CopyErrorDetails } from "../ui/Toast";
import { usePublicReview, type PublicTask } from "./usePublicReview";

const notices = {
  expired: "orchestration.webExpired", stale: "orchestration.webStale", dismissed: "orchestration.webDismissed",
} as const;

export function FleetPublicDocument(props: PublicTask & { action: typeof documentOutline | typeof followChapter }) {
  const linked = props.action === followChapter;
  const t = useT();
  const field = useRef<HTMLSelectElement>(null);
  const [pages, setPages] = useState<PublicPage[]>();
  const [selected, setSelected] = useState("");
  const [sourceId, setSourceId] = useState("");
  const [route, setRoute] = useState<ModelRoute>({ mode: "settings" });
  const page = pages?.find((entry) => entry.id === selected);
  const source = linked ? pages?.find((item) => item.id === sourceId) : undefined;
  const targets = linked ? pages?.filter((item) => source && chapterDirection(source, item)) : pages;
  const valid = !!page && validModelRoute(route) && (!linked || !!source && !!chapterDirection(source, page));
  const { live, binding, rows, operation, busy, expired, offer, notice, consent, setConsent, act, discard, refresh } =
    usePublicReview(props, {
      action: props.action, field, canReview: valid,
      matches: (expected) => expected.target.action === props.action && page?.id === expected.target.page.id
        && source?.id === expected.target.link?.page.id && matchesRoute(route, expected.route),
      load: availablePages, onLoad(data) {
        setPages(data.pages);
        setRoute(data.route);
        setSourceId("");
        setSelected("");
      },
      history: documentHistory, stop: withdrawDocument, decide: decideDocument,
      prepare: (target) => page ? reviewPage(target, page, route, source) : Promise.reject(new Error()),
      clearDraft() { setSelected(""); setSourceId(""); },
    });

  return <fieldset className="min-w-0 space-y-2 rounded border border-[var(--taomni-card-border)] p-3 text-xs"
    data-testid="fleet-web-panel" onKeyDown={(e) => {
      if (!offer || busy || e.key !== "Escape" || e.repeat || e.nativeEvent.isComposing || e.keyCode === 229) return;
      e.preventDefault();
      e.stopPropagation();
      void act("dismiss");
    }}>
    <legend className="font-medium">{t(linked ? "orchestration.webFollow" : "orchestration.webOutline")}</legend>
    <p>{t("orchestration.webHelp")}</p>
    {linked && <p data-testid="fleet-link-help">{t("orchestration.webLinkHelp")}</p>}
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
      {linked && <>
        <label className="block">{t("orchestration.webLinkSource")}
          <select data-testid="fleet-link-source" ref={field} className="taomni-input w-full"
            disabled={!!busy || !!offer} value={sourceId} onChange={(e) => {
              setSourceId(e.target.value);
              setSelected("");
            }}>
            <option value="">{t("orchestration.webChoose")}</option>
            {pages.map((p) => <option key={p.id} value={p.id} lang="en">{p.heading}</option>)}
          </select>
        </label>
        {source && <p data-testid="fleet-link-url" className="select-text break-all" dir="ltr">{source.url}</p>}
      </>}
      <label className="block">{t(linked ? "orchestration.webLinkTarget" : "orchestration.webPage")}
        <select data-testid="fleet-web-page" ref={linked ? undefined : field} className="taomni-input w-full"
          disabled={!!busy || !!offer || (linked && !source)} value={selected} onChange={(e) => setSelected(e.target.value)}>
          <option value="">{t("orchestration.webChoose")}</option>
          {targets?.map((p) => <option value={p.id} key={p.id}>{source ? t(chapterDirection(source, p) === "next"
            ? "orchestration.webLinkNext" : "orchestration.webLinkPrev", { title: p.heading }) : p.heading}</option>)}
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
          {offer.target.link && <p data-testid="fleet-link-pair">
            {t(offer.target.link.relation === "next" ? "orchestration.webLinkNext" : "orchestration.webLinkPrev",
              { title: offer.target.page.heading })} · {offer.target.link.page.url} → {offer.target.page.url}
          </p>}
          <p>{t(linked ? "orchestration.webLinkLimit" : "orchestration.webLimit")}</p>
          <p>{t("orchestration.offlineVersion", { version: offer.target.version, digest: offer.target.cliSha256 })}</p>
          <p>{t("orchestration.webTime", { time: new Date(offer.expiresAtMs).toLocaleTimeString() })}</p>
        </div>
        <label className="flex min-h-6 items-start gap-2">
          <input type="checkbox" className="taomni-checkbox" data-testid="fleet-web-consent"
            checked={consent} disabled={!!busy || expired} onChange={(e) => setConsent(e.target.checked)} />
          {t(linked ? "orchestration.webLinkConsent" : "orchestration.webConsent")}
        </label>
        <div className="flex flex-wrap gap-2">
          <Button ref={discard} data-testid="fleet-web-discard" disabled={!!busy}
            onClick={() => void act("dismiss")}>{t("orchestration.offlineBack")}</Button>
          <Button data-testid="fleet-web-confirm" variant="primary" disabled={!!busy || !consent || expired}
            onClick={() => void act("confirm")}>{t(linked ? "orchestration.webLinkStart" : "orchestration.webStart")}</Button>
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
