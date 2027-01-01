import { useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import {
  availablePages, chapterDirection, createDocumentReceipts, documentStates, matchesRoute, reviewPage,
  type PublicPage,
} from "../../lib/orchestration/documentSession";
import { canApproveLocal, documentOutline, followChapter, localAction } from "../../lib/orchestration/localPlan";
import { validModelRoute, type ModelRoute } from "../../lib/orchestration/modelReview";
import { useOrchestrationStore as fleet, type OrchestrationUiState } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { AcpProxyFields } from "../settings/AcpProxyFields";
import { Button } from "../ui/Button";
import { CopyErrorDetails } from "../ui/Toast";
import { useDeadline } from "./FleetApproval";
import { active, security } from "./useDisclosureOwner";
import { useObservedOwner } from "./useObservedOwner";
import { usePublicReview, type PublicTask } from "./usePublicReview";

const notices = {
  expired: "orchestration.webExpired", stale: "orchestration.webStale", dismissed: "orchestration.webDismissed",
} as const;

type Props = PublicTask & { action: typeof documentOutline | typeof followChapter };

// History and withdrawal do not require a free execution slot. New page
// requests and collection do. Observe both changes even between renders.
function documentOwner(state: OrchestrationUiState, id: string) {
  const tasks = state.tasks.filter((row) => row.id === id);
  const task = tasks[0];
  const auth = vault.getState();
  if (!task || tasks.length !== 1 || task.planOnly || state.selectedTaskId !== id || state.windowLabel !== "main"
    || !state.connected || state.loading || state.error || !state.subscriptionId || document.hidden
    || !security(auth, auth.securityEpoch)) return null;
  const runs = state.runs.filter((run) => run.id === task.runId);
  const action = localAction(task.requestedScope);
  if (runs.length !== 1 || (action !== documentOutline && action !== followChapter)
    || task.requestedScope?.length !== 2 || !task.requestedScope.includes("worktree:read") || task.parentTaskId
    || (task.activeDispatchId && state.tasks.some((row) => row.id !== id && row.activeDispatchId === task.activeDispatchId))) return null;
  return JSON.stringify([state.generation, state.subscriptionId, auth.securityEpoch, action, canApproveLocal(task, state.capabilities, action),
    task.runId, runs[0].state, task.agentId, task.revision, task.activeDispatchId, task.state, task.dispatchState, task.slotHeld, task.operationId]);
}

export function FleetPublicDocument(props: Props) {
  const session = useObservedOwner(props.task.id, documentOwner);
  const runnable = fleet((s) => active(s, props) && canApproveLocal(props.task, s.capabilities, props.action));
  const [closed, setClosed] = useState<string>();
  if (!session.binding) return null;
  return <DocumentPanel key={session.binding} {...props} readOnly={!runnable}
    current={session.current} closed={closed} close={setClosed} />;
}

function DocumentPanel(props: Props & { current(): boolean; closed?: string; close(id: string): void }) {
  const linked = props.action === followChapter;
  const t = useT();
  const field = useRef<HTMLSelectElement>(null);
  const [pages, setPages] = useState<PublicPage[]>();
  const [selected, setSelected] = useState("");
  const [sourceId, setSourceId] = useState("");
  const [route, setRoute] = useState<ModelRoute>({ mode: "settings" });
  const [receipts] = useState(createDocumentReceipts);
  const page = pages?.find((entry) => entry.id === selected);
  const source = linked ? pages?.find((item) => item.id === sourceId) : undefined;
  const targets = linked ? pages?.filter((item) => source && chapterDirection(source, item)) : pages;
  const valid = !!page && validModelRoute(route) && (!linked || !!source && !!chapterDirection(source, page));
  const { live, binding, rows, operation, busy, expired, offer, notice, consent, setConsent, act, discard, refresh } =
    usePublicReview(props, {
      action: props.action, field, canReview: valid,
      matches: (expected) => props.current() && expected.target.action === props.action && page?.id === expected.target.page.id
        && source?.id === expected.target.link?.page.id && matchesRoute(route, expected.route),
      load: (target) => props.current() ? availablePages(target) : Promise.reject(new Error()), onLoad(data) {
        setPages(data.pages);
        setRoute(data.route);
        setSourceId("");
        setSelected("");
      },
      history: (target) => props.current() ? receipts.history(target) : Promise.reject(new Error()),
      stop: (target, id) => props.current() ? receipts.stop(target, id) : Promise.reject(new Error()),
      decide: receipts.decide,
      prepare: (target) => props.current() && page ? reviewPage(target, page, route, source) : Promise.reject(new Error()),
      clearDraft() { setSelected(""); setSourceId(""); },
    });
  const ready = operation?.state === "ready" ? operation : undefined;
  const elapsed = useDeadline(ready?.expiresAtMs);
  useLayoutEffect(() => {
    if (ready && elapsed) props.close(ready.operationId);
  }, [elapsed, ready, props.close]);
  const ended = ready && (elapsed || props.closed === ready.operationId);
  const trusted = notice !== "stale" && busy !== "load";
  const visible = trusted ? rows?.filter((row) => row.state !== "ready" || row === ready) : undefined;
  const previous = visible && visible.length !== rows?.length;
  const label = notice === "stale" ? notices.stale : ended ? "orchestration.dbCollectionEnded"
    : notice ? notices[notice] : previous ? "orchestration.dbPriorCollection" : undefined;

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
      {trusted && operation && !ended && <Button data-testid="fleet-web-stop" busy={busy === "stop"}
        disabled={!!busy || operation.state === "cancelling"} onClick={() => void act("stop")}>
        {t("orchestration.offlineStop")}
      </Button>}
    </div>
    {label && <div role={notice === "stale" ? "alert" : "status"} data-testid="fleet-web-notice">
      {t(label)}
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
    {visible && <ul className="max-h-40 space-y-1 overflow-auto" data-testid="fleet-web-history"
      aria-live="polite" aria-label={t("orchestration.webHistory")}>
      {!visible.length && !previous && <li>{t("orchestration.webEmpty")}</li>}
      {visible.map((row) => <li key={row.operationId} className="break-all">
        {new Date(row.startedAtMs).toLocaleString()} · {row.operationId} · {t(
          row.state !== "ready" ? documentStates[row.state]
            : ended || !live || busy === "stop" ? "orchestration.webUnavailable"
            : receipts.verified(row.operationId) ? documentStates.ready : "orchestration.webPending",
        )}
      </li>)}
    </ul>}
  </fieldset>;
}
