import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useLocale, useT } from "../../lib/i18n";
import {
  costRecheck, costReport, recoveredReport, providerKey, utcDate, utcDay, utcToday, validCostScope,
  type CostAction, type CostRecheck, type CostJob, type CostProvider, type CostSelection, type CostView,
} from "../../lib/orchestration/costReport";
import { validModelRoute, type ModelRoute } from "../../lib/orchestration/modelReview";
import { useUsageOwner } from "./useUsageOwner";
import { AcpProxyFields } from "../settings/AcpProxyFields";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";
import { usd } from "./budgetPeriod";

const providers = {
  openai: { label: "OpenAI", prefix: "proj_", url: "https://api.openai.com/v1/organization/costs" },
  anthropic: { label: "Claude Console", prefix: "wrkspc_", url: "https://api.anthropic.com/v1/organizations/analytics/cost" },
};
const failure = {
  route: "costRouteError", limited: "costLimited", timeout: "costTimeout", invalid: "costResponses",
  permission: "costPermission", service: "costService", cancelled: "costCancelled",
};
const stage = {
  pending: "costPending", reading: "costReading", cancelling: "costCancelling", cancelled: "costCancelled",
  ready: "costReady", failed: "costFailed", expired: "costExpired",
};
const running = (job: CostJob | null | undefined) => job?.status === "reading" || job?.status === "cancelling";

function DailyCosts({ job }: { job: CostJob }) {
  const t = useT();
  const { locale } = useLocale();
  const report = job.summary;
  if (!report) return null;
  const money = (amount: string | null) => amount === null ? t("orchestration.costUnknown")
    : amount.startsWith("-") ? "−$" + usd(amount.slice(1)) : "$" + usd(amount);
  const complete = report.reportedDays === report.days.length;
  return <div className="space-y-1" data-testid="usage-cost-results">
    <p role="status">{t(complete ? "orchestration.costComplete" : "orchestration.costOmitted",
      { count: report.reportedDays, days: report.days.length })}</p>
    {report.refreshedAtMs && <p>{t("orchestration.costFresh", { time: new Date(report.refreshedAtMs).toLocaleString(locale) })}</p>}
    <div className="max-h-64 overflow-auto" tabIndex={0} role="region" aria-label={t("orchestration.costReady")}>
      <table className="w-full text-left tabular-nums">
        <thead><tr>
          <th scope="col">{t("orchestration.costDay")}</th>
          <th scope="col">{t(job.selection.provider === "openai" ? "orchestration.costDetail" : "orchestration.costPrecredit")}</th>
          <th scope="col">{t("orchestration.costList")}</th>
        </tr></thead>
        <tbody>{report.days.map((day) => <tr key={day.startMs}>
          <th scope="row" className="font-normal">{utcDate(day.startMs)}</th>
          <td>{money(day.amountNano)}</td>
          <td>{money(day.listNano)}</td>
        </tr>)}</tbody>
        <tfoot><tr>
          <th scope="row">{t("orchestration.costSubtotal")}</th>
          <td>{money(report.amountNano)}</td>
          <td>{money(report.listNano)}</td>
        </tr></tfoot>
      </table>
    </div>
  </div>;
}

type Props = { generation: string; epoch: number };
type Busy = CostAction["type"] | "confirm";
export function FleetCostReport({ generation, epoch }: Props) {
  const owner = useUsageOwner(generation, epoch);
  return owner.key ? <Report key={owner.key} generation={generation} owned={owner.current} /> : null;
}

function Report({ generation, owned }: { generation: string; owned: () => boolean }) {
  const t = useT();
  const { locale } = useLocale();
  const group = useId();
  const hint = useId();
  const [expanded, setExpanded] = useState(false);
  const [view, setView] = useState<CostView>();
  const [error, setError] = useState<string>();
  const [busy, setBusy] = useState<Busy>();
  const [provider, setProvider] = useState<CostProvider>("openai");
  const [project, setProject] = useState("");
  const [from, setFrom] = useState(() => utcDate(utcToday() - 7 * utcDay));
  const [until, setUntil] = useState(() => utcDate(utcToday()));
  const [route, setRoute] = useState<ModelRoute>({ mode: "settings" });
  const [hasKey, setHasKey] = useState(false);
  const key = useRef<HTMLInputElement>(null);
  const origin = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const clear = useRef<HTMLButtonElement>(null);
  const mounted = useRef(false);
  const pending = useRef(false);
  const recheck = useRef<CostRecheck | null>(null);
  const decision = useRef<AbortController | null>(null);
  const operation = useRef(0);
  const job = view?.job;
  const selection: CostSelection = { provider, project, startMs: Date.parse(from), endMs: Date.parse(until) };
  const waiting = job?.status === "pending";
  const expired = useDeadline(waiting ? job.expiresAtMs : undefined);
  const active = running(job);
  const acceptedRoute = job?.route ?? route;
  const via = acceptedRoute.mode === "custom" ? acceptedRoute.url :
    t(acceptedRoute.mode === "settings" ? "orchestration.usageProxySettings" : "orchestration.usageProxyDirect");

  function live() {
    return mounted.current && owned();
  }

  function erase() {
    if (key.current) key.current.value = "";
    setHasKey(false);
  }

  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      recheck.current = null;
      operation.current++;
      decision.current?.abort();
      if (key.current) key.current.value = "";
    };
  }, []);

  useLayoutEffect(() => {
    if (busy || !expanded) return;
    const doc = origin.current?.ownerDocument;
    if (doc?.activeElement === doc?.body) (cancel.current ?? clear.current ?? origin.current)?.focus({ preventScroll: true });
  }, [busy, job?.status, expanded]);

  useEffect(() => {
    if (!expired) return;
    decision.current?.abort();
    erase();
  }, [expired]);
  useEffect(() => {
    if (!active || busy || error || !expanded) return;
    const id = operation.current;
    let closed = false;
    const timer = setTimeout(async () => {
      if (closed || pending.current || !live()) return;
      try {
        const next = await costReport(generation, { type: "status" }, view);
        if (!closed && id === operation.current && live()) setView(next);
      } catch {
        if (!closed && id === operation.current && live()) setError("orchestration.costInvalid");
      }
    }, 750);
    return () => { closed = true; clearTimeout(timer); };
  }, [active, busy, error, expanded, generation, view]);

  async function issue(action: CostAction | { type: "confirm" }) {
    if (!live() || pending.current) return;
    pending.current = true;
    const id = ++operation.current;
    setBusy(action.type);
    setError(undefined);
    try {
      let command: CostAction;
      if (action.type === "confirm") {
        if (!view || !job || !waiting || expired || (!view.previewOnly && !hasKey)) return;
        const scope = job.selection;
        const field = key.current;
        const original = field?.value ?? "";
        if (!view.previewOnly && !providerKey(scope.provider, original)) return;
        const controller = new AbortController();
        decision.current = controller;
        const confirmed = await confirmAppDialog({
          signal: controller.signal, danger: true, title: t("orchestration.costReview"),
          message: t(view.previewOnly ? "orchestration.costPreviewConfirm" : "orchestration.costConfirm", {
            target: scope.project, from: utcDate(scope.startMs), last: utcDate(scope.endMs - utcDay),
            url: providers[scope.provider].url, route: via,
          }),
          confirmLabel: t("orchestration.costSubmit"),
        });
        decision.current = null;
        if (!live() || id !== operation.current || controller.signal.aborted || !confirmed
          || Date.now() >= job.expiresAtMs || (!view.previewOnly && (key.current !== field || field?.value !== original))) return;
        command = view.previewOnly ? { type: "exercise", review: job.review }
          : { type: "start", review: job.review, confirmed: true, key: original };
      } else {
        command = action;
      }
      const prior = recheck.current;
      if (view) recheck.current = costRecheck(view, command);
      const response = costReport(generation, command, view);
      erase();
      const next = await response;
      if (!live() || id !== operation.current) return;
      if (prior && !recoveredReport(next, prior)) throw new Error();
      recheck.current = null;
      setView(next);
      setRoute(next.route);
    } catch {
      if (live() && id === operation.current) {
        if (!recheck.current && view) recheck.current = costRecheck(view, { type: "status" });
        setError(action.type === "review" ? "orchestration.costReviewFailed" : "orchestration.costInvalid");
        setView(undefined);
      }
    } finally {
      pending.current = false;
      if (mounted.current) { erase(); setBusy(undefined); }
    }
  }

  function toggle() {
    if (pending.current || !live()) return;
    if (expanded) {
      ++operation.current;
      setExpanded(false);
      recheck.current = null;
      erase();
      setView(undefined);
      setError(undefined);
      setProject("");
    } else {
      setExpanded(true);
      void issue({ type: "status" });
    }
  }

  return <section className="space-y-2 text-xs">
    <Button ref={origin} aria-controls={group} aria-expanded={expanded} data-testid="usage-cost-open"
      disabled={!!busy} busy={busy === "status" && !view} onClick={toggle}>
      {t(expanded ? "orchestration.costHide" : "orchestration.costOpen")}
    </Button>
    <div id={group} hidden={!expanded} className="min-w-0 space-y-2 rounded border border-[var(--taomni-card-border)] p-3">
      <p>{t("orchestration.costHelp")}</p>
      {error && <p role="alert" data-testid="usage-cost-error">{t(error)}</p>}
      {(error || job) && <Button data-testid="usage-cost-refresh" disabled={!!busy}
        busy={busy === "status"} onClick={() => void issue({ type: "status" })}>{t("orchestration.costRead")}</Button>}
      {view && !job && <fieldset className="min-w-0 space-y-2" disabled={!!busy}>
        <div className="flex flex-wrap items-end gap-2">
          <label>{t("orchestration.costProvider")}
            <select className="taomni-input block w-full" data-testid="usage-cost-provider" value={provider}
              onChange={(e) => { setProject(""); setProvider(e.target.value as CostProvider); }}>
              <option value="openai">OpenAI</option>
              <option value="anthropic">Claude Console</option>
            </select>
          </label>
          <label className="min-w-0 flex-1">{t(provider === "openai" ? "orchestration.costProject" : "orchestration.costWorkspace")}
            <input className="taomni-input w-full" data-testid="usage-cost-project" autoComplete="off" spellCheck={false}
              aria-describedby={hint} value={project} onChange={(e) => setProject(e.target.value)}
              onKeyDown={(e) => {
                if (e.defaultPrevented || e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229
                  || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey || e.repeat) return;
                if (e.key === "Escape" && project) { e.preventDefault(); e.stopPropagation(); setProject(""); }
                if (e.key === "Enter" && validCostScope(selection) && validModelRoute(route)) {
                  e.preventDefault();
                  void issue({ type: "review", selection, route });
                }
              }} />
          </label>
        </div>
        <div className="flex flex-wrap gap-2">
          <label>{t("orchestration.costFirst")}
            <input className="taomni-input block w-full" data-testid="usage-cost-from" type="date" aria-describedby={hint}
              min={utcDate(utcToday() - 364 * utcDay)} max={utcDate(utcToday() - utcDay)}
              value={from} onChange={(e) => setFrom(e.target.value)} />
          </label>
          <label>{t("orchestration.costUntil")}
            <input className="taomni-input block w-full" data-testid="usage-cost-until" type="date" aria-describedby={hint}
              min={utcDate(utcToday() - 363 * utcDay)} max={utcDate(utcToday())}
              value={until} onChange={(e) => setUntil(e.target.value)} />
          </label>
        </div>
        <p id={hint} data-testid="usage-cost-hint">{t("orchestration.costScopeHint", { prefix: providers[provider].prefix })}</p>
        <p>{t("orchestration.costRoute")}</p>
        <AcpProxyFields includeSession={false} testIdPrefix="usage-cost-route"
          mode={route.mode === "settings" ? "app" : route.mode === "custom" ? "manual" : "direct"}
          proxyUrl={route.mode === "custom" ? route.url : ""}
          onChange={(patch) => {
            if (patch.proxy_mode === "app") setRoute({ mode: "settings" });
            else if (patch.proxy_mode === "direct") setRoute({ mode: "direct" });
            else setRoute({ mode: "custom", url: patch.proxy_url ?? "" });
          }} />
        {!validModelRoute(route) && <p role="alert">{t("orchestration.modelProxyInvalid")}</p>}
        <Button data-testid="usage-cost-review" busy={busy === "review"} disabled={!validCostScope(selection) || !validModelRoute(route)}
          onClick={() => void issue({ type: "review", selection, route })}>{t("orchestration.costReview")}</Button>
      </fieldset>}
      {job && <>
        <p data-testid="usage-cost-target" className="break-all">
          {providers[job.selection.provider].url} · {job.selection.project} · {utcDate(job.selection.startMs)}
          {" – "}{utcDate(job.selection.endMs - utcDay)} UTC · {via}
        </p>
        <p role={job.reason ? "alert" : "status"} data-testid="usage-cost-status">
          {t(`orchestration.${expired ? "costExpired" : stage[job.status]}`)}
          {job.reason && " " + t(`orchestration.${failure[job.reason]}`)}
        </p>
        {!waiting && <div data-testid="usage-cost-progress">
          <p>{t("orchestration.costProgress", { bytes: job.bytes, pages: job.pages })}</p>
          {job.total !== null && <p>{t("orchestration.costPageTotal", { total: job.total })}</p>}
          {active && <progress aria-label={t("orchestration.costReading")} max={job.total ?? undefined}
            value={job.total === null ? undefined : job.bytes} />}
        </div>}
        {active && <p>{t("orchestration.costReopen")}</p>}
        {job.status === "ready" && <DailyCosts job={job} />}
        {waiting && !expired && <div className="space-y-1">
          <p>{t("orchestration.modelExpiry", { time: new Date(job.expiresAtMs).toLocaleTimeString(locale) })}</p>
          {view.previewOnly ? <p data-testid="usage-cost-exercise">{t("orchestration.costExercise")}</p> : <>
            <p>{t("orchestration.costKeyHelp", { provider: providers[job.selection.provider].label })}</p>
            <label>{t("orchestration.costKey")}
              <input className="taomni-input w-full" type="password" autoComplete="off" spellCheck={false}
                data-testid="usage-cost-key" ref={key} disabled={!!busy} maxLength={513}
                onChange={(e) => setHasKey(providerKey(job.selection.provider, e.target.value))}
                onKeyDown={(e) => {
                  if (e.defaultPrevented || e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229
                    || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey || e.repeat) return;
                  if (e.key === "Escape" && e.currentTarget.value) { e.preventDefault(); e.stopPropagation(); erase(); }
                  if (e.key === "Enter" && hasKey) { e.preventDefault(); void issue({ type: "confirm" }); }
                }} />
            </label>
          </>}
        </div>}
        <div className="flex flex-wrap gap-2">
          {(waiting || active) && !expired && <Button ref={cancel} data-testid="usage-cost-cancel"
            busy={busy === "cancel" || job.status === "cancelling"} disabled={!!busy}
            onClick={() => void issue({ type: "cancel", review: job.review })}>{t("orchestration.costStop")}</Button>}
          {waiting && !expired && <Button data-testid="usage-cost-send" disabled={!!busy || (!view.previewOnly && !hasKey)}
            busy={busy === "confirm"} onClick={() => void issue({ type: "confirm" })}>{t("orchestration.costSubmit")}</Button>}
          {(!waiting && !active || expired) && <Button ref={clear} data-testid="usage-cost-clear" disabled={!!busy}
            busy={busy === "clear"} onClick={() => void issue({ type: "clear", review: job.review })}>{t("orchestration.costDrop")}</Button>}
        </div>
      </>}
    </div>
  </section>;
}
