import { useId, useLayoutEffect, useRef } from "react";
import { useLocale, useT } from "../../lib/i18n";
import {
  databaseStates, validDatabaseRoute, type DatabaseRecord, type PgStatsTarget,
} from "../../lib/orchestration/databaseSession";
import { AcpProxyFields } from "../settings/AcpProxyFields";
import { Button } from "../ui/Button";
import { endpoint, Picker } from "./FleetDatabaseTarget";
import { type DisclosureTask } from "./useDisclosureOwner";
import { usePostgresStats, useStatsOwner, type StatsProps } from "./usePostgresStats";

const notices = {
  dismissed: "orchestration.dbDismissed",
  expired: "orchestration.pgStatsExpired",
  changed: "orchestration.pgStatsChanged",
  unknown: "orchestration.pgStatsUnknown",
  lost: "orchestration.pgStatsLost",
} as const;

const states = {
  ...databaseStates,
  failed: "orchestration.pgStatsFailed",
  permissions: "orchestration.pgStatsPermissions",
  ready: "orchestration.pgStatsReady",
  consumed: "orchestration.pgStatsConsumed",
  unconfirmed: "orchestration.pgStatsUnconfirmed",
} as const;

export function FleetPostgresStats(props: DisclosureTask) {
  const { owner, runnable } = useStatsOwner(props);
  if (!owner) return null;
  const { task, readOnly, generation, epoch } = props;
  const key = JSON.stringify([owner, generation, epoch, task.runId, task.id, task.revision, task.agentId,
    task.activeDispatchId, task.operationId, task.slotHeld, task.state, task.dispatchState, readOnly]);
  return <Panel key={key} {...props} owner={owner} runnable={runnable} />;
}

function Identity({ target }: { target: PgStatsTarget }) {
  const t = useT();
  return <dl className="space-y-1" data-testid="fleet-pg-stats-identity">
    <dt>{t("orchestration.dbServer")}</dt>
    <dd className="break-all font-mono">{endpoint(target)}</dd>
    <dd>{t(target.environment === "test" ? "orchestration.dbTest" : "orchestration.dbDev")}</dd>
    <dt>{t("orchestration.pgStatsPins")}</dt>
    <dd className="font-mono">{t("orchestration.pgStatsPinValues", { ...target.relationStats })}</dd>
    <dt>{t("orchestration.pgStatsDigest")}</dt>
    <dd className="break-all font-mono">{target.targetRef}</dd>
  </dl>;
}

function Records({ items }: { items?: DatabaseRecord[] }) {
  const { locale } = useLocale();
  const t = useT();
  return <div data-testid="fleet-pg-stats-history">
    <h5 className="font-medium">{t("orchestration.dbHistory")}</h5>
    {items?.length === 0 && <p>{t("orchestration.dbEmpty")}</p>}
    <ol className="space-y-2">
      {items?.map((row) => <li key={row.operationId} className="space-y-1">
        <p>{t(states[row.state])}</p>
        {row.state === "ready" && <p>{t("orchestration.dbUntil", {
          time: new Date(row.expiresAtMs).toLocaleTimeString(locale),
        })}</p>}
        <p className="break-all font-mono">{row.dispatchId} · {row.operationId}</p>
        <p className="text-[var(--taomni-text-muted)]">{new Date(row.updatedAtMs).toLocaleString(locale)}</p>
      </li>)}
    </ol>
  </div>;
}

function Panel(props: StatsProps & { runnable: boolean }) {
  const t = useT();
  const { locale } = useLocale();
  const { task, runnable } = props;
  const routeError = useId();
  const view = usePostgresStats(props);
  const { busy, history, catalog, notice, focus, live, ticket, target, route, act, setFocus } = view;
  const opening = busy === "list" || !!catalog.length;
  const locked = !!busy || !runnable;
  const dismiss = useRef<HTMLButtonElement>(null);
  const picker = useRef<HTMLDivElement>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    if (!focus || busy) return;
    const control = focus === "dismiss" ? dismiss.current
      : focus === "picker" ? picker.current?.querySelector<HTMLElement>("select, button")
      : focus === "list" && !list.current?.disabled ? list.current : refresh.current;
    control?.focus();
    setFocus(undefined);
  }, [busy, focus, setFocus]);

  const via = route.mode === "custom" ? route.url
    : t(route.mode === "settings" ? "orchestration.usageProxySettings" : "orchestration.usageProxyDirect");
  return <section data-testid="fleet-pg-stats" className="space-y-2 break-words rounded border border-[var(--taomni-card-border)] p-3 text-xs"
    onKeyDown={(event) => {
      if (event.key !== "Escape" || !opening || busy === "start" || event.repeat || event.defaultPrevented
        || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229 || event.target instanceof HTMLSelectElement) return;
      event.stopPropagation();
      event.preventDefault();
      view.dismiss();
    }}>
    <h4 className="font-semibold">{t("orchestration.pgStatsTitle")}</h4>
    <p>{t(runnable ? "orchestration.pgStatsHint" : "orchestration.dbReadOnly")}</p>
    <div className="flex flex-wrap items-center gap-2">
      <Button ref={refresh} data-testid="fleet-pg-stats-refresh" disabled={!!busy || opening}
        busy={busy === "refresh"} onClick={() => void act("refresh")}>{t("orchestration.dbRefresh")}</Button>
      <Button ref={list} data-testid="fleet-pg-stats-list" disabled={locked || opening || !history || !!live}
        busy={busy === "list"} onClick={() => void act("list")}>{t("orchestration.dbList")}</Button>
      {live && live.state !== "cancelling" && <Button data-testid="fleet-pg-stats-cancel"
        disabled={!!busy || props.readOnly} busy={busy === "cancel"} onClick={() => void act("cancel")}>
        {t(live.state === "ready" ? "orchestration.dbWithdraw" : "orchestration.dbStop")}
      </Button>}
    </div>
    {notice && <p data-testid="fleet-pg-stats-notice" role={notice === "dismissed" ? "status" : "alert"}>
      {t(notices[notice])}
    </p>}
    {opening && <div className="space-y-2">
      {!ticket && catalog.length > 0 && <fieldset disabled={locked} className="min-w-0 space-y-2">
        <div ref={picker}><Picker targets={catalog} selected={target} onChange={view.select} /></div>
        {target && <Identity target={target} />}
        <AcpProxyFields testIdPrefix="fleet-db-route" includeSession={false}
          fieldContext={{ label: t("orchestration.pgStatsRoute"), invalid: !validDatabaseRoute(route), errorId: routeError }}
          mode={route.mode === "custom" ? "manual" : route.mode === "settings" ? "app" : "direct"}
          proxyUrl={route.mode === "custom" ? route.url : ""}
          onChange={(patch) => view.changeRoute(patch.proxy_mode === "app" ? { mode: "settings" }
            : patch.proxy_mode === "direct" ? { mode: "direct" } : { mode: "custom", url: patch.proxy_url ?? "" })} />
        {!validDatabaseRoute(route) && <p id={routeError} role="alert">{t("orchestration.dbRouteInvalid")}</p>}
      </fieldset>}
      {ticket && target && <fieldset className="min-w-0 space-y-2" disabled={locked}>
        <legend className="font-medium">{t("orchestration.pgStatsRelease")}</legend>
        <Identity target={target} />
        <p className="break-all" data-testid="fleet-pg-stats-recipient">{t("orchestration.pgStatsRecipient", {
          agent: task.agentId, task: task.id, run: task.runId, dispatch: task.activeDispatchId ?? "", route: via,
          time: new Date(ticket.expiresAtMs).toLocaleTimeString(locale),
        })}</p>
        <label className="flex min-h-6 items-start gap-2">
          <input className="taomni-checkbox" type="checkbox" data-testid="fleet-pg-stats-role"
            checked={view.noBusinessAccess} onChange={(e) => view.checkRole(e.target.checked)} />
          {t("orchestration.pgStatsRole")}
        </label>
        <label className="flex min-h-6 items-start gap-2">
          <input className="taomni-checkbox" type="checkbox" data-testid="fleet-pg-stats-estimates"
            checked={view.acceptApproximation} onChange={(e) => view.checkEstimate(e.target.checked)} />
          {t("orchestration.pgStatsEstimates")}
        </label>
        {!view.ready && <p>{t("orchestration.pgStatsBoth")}</p>}
      </fieldset>}
      <div className="flex flex-wrap items-center gap-2">
        <Button ref={dismiss} data-testid="fleet-pg-stats-dismiss" disabled={busy === "start"}
          onClick={view.dismiss}>{t("orchestration.pgStatsDismiss")}</Button>
        {ticket ? <Button data-testid="fleet-pg-stats-start" variant="primary" disabled={locked || !view.ready}
          busy={busy === "start"} onClick={() => void act("start")}>{t("orchestration.dbConfirm")}</Button>
          : catalog.length > 0 && <Button data-testid="fleet-pg-stats-review"
            disabled={locked || !target || !validDatabaseRoute(route)} busy={busy === "review"}
            onClick={() => void act("review")}>{t("orchestration.dbReview")}</Button>}
      </div>
    </div>}
    <Records items={history} />
  </section>;
}
