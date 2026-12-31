// Shared keyboard and route behavior only. Authorization and projection
// labels are supplied by the owner of the specific operation.
import { useId, useLayoutEffect, useRef, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import { useLocale, useT } from "../../lib/i18n";
import { validDatabaseRoute, type DatabaseRecord } from "../../lib/orchestration/databaseSession";
import { AcpProxyFields } from "../settings/AcpProxyFields";
import { Picker } from "./FleetDatabaseTarget";
import type { SelectionProps, useCatalogSelection } from "./useCatalogSelection";
import { Button } from "../ui/Button";

type View = ReturnType<typeof useCatalogSelection>;
type StateLabels = Record<DatabaseRecord["state"], Parameters<ReturnType<typeof useT>>[0]>;

function SelectionRecords({ items, states }: { items?: DatabaseRecord[]; states: StateLabels }) {
  const t = useT();
  const { locale } = useLocale();
  return <>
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
  </>;
}

function useSelectionControls(view: Pick<View, "focus" | "setFocus" | "busy" | "catalog" | "dismiss">) {
  const { focus, setFocus, busy, catalog } = view;
  const opening = busy === "list" || !!catalog.length;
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

  function escape(event: KeyboardEvent<HTMLElement>) {
    if (event.key !== "Escape" || !opening || busy === "start" || busy === "bind" || event.repeat || event.defaultPrevented
      || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229 || event.target instanceof HTMLSelectElement) return;
    event.stopPropagation();
    event.preventDefault();
    view.dismiss();
  }

  return { opening, dismiss, picker, refresh, list, escape };
}

function SelectionPicker({ picker, label, view, children }: {
  picker: RefObject<HTMLDivElement | null>;
  label: string;
  view: Pick<View, "catalog" | "target" | "route" | "select" | "changeRoute">;
  children: ReactNode;
}) {
  const t = useT();
  const routeError = useId();
  const { catalog, target, route } = view;
  return <>
    <div ref={picker}><Picker targets={catalog} selected={target} onChange={view.select} /></div>
    {children}
    <AcpProxyFields testIdPrefix="fleet-db-route" includeSession={false}
      fieldContext={{ label, invalid: !validDatabaseRoute(route), errorId: routeError }}
      mode={route.mode === "custom" ? "manual" : route.mode === "settings" ? "app" : "direct"}
      proxyUrl={route.mode === "custom" ? route.url : ""}
      onChange={(patch) => view.changeRoute(patch.proxy_mode === "app" ? { mode: "settings" }
        : patch.proxy_mode === "direct" ? { mode: "direct" } : { mode: "custom", url: patch.proxy_url ?? "" })} />
    {!validDatabaseRoute(route) && <p id={routeError} role="alert">{t("orchestration.dbRouteInvalid")}</p>}
  </>;
}

type Controls = Record<"panel" | "list" | "refresh" | "cancel" | "notice" | "recipient" | "role"
  | "projection" | "start" | "dismiss" | "review" | "history", string>;
type Labels = Record<"title" | "hint" | "route" | "release" | "recipient" | "role" | "projection"
  | "both" | "dismiss", string> & { list?: string };

export function CatalogReviewPanel({ task, readOnly, runnable, view, identity, ids, labels, notices, states, enrollment }: {
  task: SelectionProps["task"];
  readOnly: boolean;
  runnable: boolean;
  view: View;
  identity: ReactNode;
  enrollment?: { fields: ReactNode; submit: ReactNode };
  ids: Controls;
  labels: Labels;
  notices: Record<NonNullable<View["notice"]>, string>;
  states: StateLabels;
}) {
  const t = useT();
  const { locale } = useLocale();
  const { busy, history, catalog, notice, live, ticket, target, route, act } = view;
  const { opening, dismiss, picker, refresh, list, escape } = useSelectionControls(view);
  const locked = !!busy || !runnable;
  const via = route.mode === "custom" ? route.url
    : t(route.mode === "settings" ? "orchestration.usageProxySettings" : "orchestration.usageProxyDirect");
  return <section data-testid={ids.panel} className="space-y-2 break-words rounded border border-[var(--taomni-card-border)] p-3 text-xs"
    onKeyDown={escape}>
    <h4 className="font-semibold">{t(labels.title)}</h4>
    <p>{t(runnable ? labels.hint : "orchestration.dbReadOnly")}</p>
    <div className="flex flex-wrap items-center gap-2">
      <Button ref={refresh} data-testid={ids.refresh} disabled={!!busy || opening}
        busy={busy === "refresh"} onClick={() => void act("refresh")}>{t("orchestration.dbRefresh")}</Button>
      <Button ref={list} data-testid={ids.list} disabled={locked || opening || !history || !!live}
        busy={busy === "list"} onClick={() => void act("list")}>{t(labels.list ?? "orchestration.dbList")}</Button>
      {live && live.state !== "cancelling" && <Button data-testid={ids.cancel}
        disabled={!!busy || readOnly} busy={busy === "cancel"} onClick={() => void act("cancel")}>
        {t(live.state === "ready" ? "orchestration.dbWithdraw" : "orchestration.dbStop")}
      </Button>}
    </div>
    {notice && <p data-testid={ids.notice} role={notice === "dismissed" ? "status" : "alert"}>
      {t(notices[notice])}
    </p>}
    {opening && <div className="space-y-2">
      {!ticket && catalog.length > 0 && <fieldset disabled={locked} className="min-w-0 space-y-2">
        <SelectionPicker picker={picker} label={t(labels.route)} view={view}>
          {identity}
        </SelectionPicker>
      </fieldset>}
      {ticket && target && <fieldset className="min-w-0 space-y-2" disabled={locked}>
        <legend className="font-medium">{t(labels.release)}</legend>
        {identity}
        <p className="break-all" data-testid={ids.recipient}>{t(labels.recipient, {
          agent: task.agentId, task: task.id, run: task.runId, dispatch: task.activeDispatchId ?? "", route: via,
          time: new Date(ticket.expiresAtMs).toLocaleTimeString(locale),
        })}</p>
        {ticket.needsOracleReader || ticket.needsFlagsReader ? enrollment?.fields : <>
          <label className="flex min-h-6 items-start gap-2">
            <input className="taomni-checkbox" type="checkbox" data-testid={ids.role}
              checked={view.exactAuthority} onChange={(e) => view.checkAuthority(e.target.checked)} />
            {t(labels.role)}
          </label>
          <label className="flex min-h-6 items-start gap-2">
            <input className="taomni-checkbox" type="checkbox" data-testid={ids.projection}
              checked={view.exactProjection} onChange={(e) => view.checkProjection(e.target.checked)} />
            {t(labels.projection)}
          </label>
          {!view.ready && <p>{t(labels.both)}</p>}
        </>}
      </fieldset>}
      <div className="flex flex-wrap items-center gap-2">
        <Button ref={dismiss} data-testid={ids.dismiss} disabled={busy === "start" || busy === "bind"}
          onClick={view.dismiss}>{t(labels.dismiss)}</Button>
        {ticket?.needsOracleReader || ticket?.needsFlagsReader ? enrollment?.submit : ticket ? <Button data-testid={ids.start} variant="primary" disabled={locked || !view.ready}
          busy={busy === "start"} onClick={() => void act("start")}>{t("orchestration.dbConfirm")}</Button>
          : catalog.length > 0 && <Button data-testid={ids.review}
            disabled={locked || !target || !validDatabaseRoute(route)} busy={busy === "review"}
            onClick={() => void act("review")}>{t("orchestration.dbReview")}</Button>}
      </div>
    </div>}
    <div data-testid={ids.history}><SelectionRecords items={history} states={states} /></div>
  </section>;
}
