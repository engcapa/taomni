import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useLocale, useT } from "../../lib/i18n";
import { createSelectionReceipts } from "../../lib/orchestration/catalogSelection";
import {
  databaseStates, databaseTask, liveRecord, readDatabaseCatalog, redisSetAction, selectedDatabase,
  validDatabaseRoute, validSetTarget, type DatabaseRecord, type DatabaseRoute, type PublicSetTarget,
} from "../../lib/orchestration/databaseSession";
import { decideSet, reviewSet, startSetReceipt } from "../../lib/orchestration/redisMembership";
import { useOrchestrationStore as fleet, type OrchestrationUiState } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { AcpProxyFields } from "../settings/AcpProxyFields";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";
import { endpoint, Picker } from "./FleetDatabaseTarget";
import { active, security, type DisclosureTask } from "./useDisclosureOwner";
import { useHashConsent } from "./useHashConsent";
import { useObservedOwner } from "./useObservedOwner";

const states = {
  ...databaseStates,
  reading: "orchestration.redisReading",
  failed: "orchestration.redisSetFailed",
  permissions: "orchestration.redisSetPermissions",
  ready: "orchestration.redisSetReady",
  consumed: "orchestration.redisSetConsumed",
} as const;

// History and cancellation remain available to the main owner after losing
// read permission. Such a change must still retire every prior selection.
function setOwner(s: OrchestrationUiState, id: string) {
  const vault = useVaultStore.getState();
  if (!s.connected || s.loading || s.error || s.windowLabel !== "main" || !s.subscriptionId
    || s.page !== "feed" || s.newRunOpen || s.settingsOpen || s.selectedTaskId !== id
    || !security(vault, vault.securityEpoch) || document.hidden) return null;
  const matches = s.tasks.filter((t) => t.id === id);
  const task = matches[0];
  if (matches.length !== 1 || !task || task.planOnly || task.parentTaskId || task.requestedScope?.length !== 2
    || !task.requestedScope.includes("worktree:read") || selectedDatabase(task.requestedScope) !== redisSetAction) return null;
  const runs = s.runs.filter((run) => run.id === task.runId);
  if (runs.length !== 1) return null;
  return JSON.stringify([s.generation, s.subscriptionId, vault.securityEpoch, task.runId, runs[0].createdAtMs,
    runs[0].state, id, task.createdAtMs, task.agentId, task.revision, task.operationId, task.activeDispatchId,
    task.state, task.dispatchState, task.slotHeld, databaseTask(task, s.capabilities),
    !!task.activeDispatchId && s.tasks.some((other) => other.id !== id && other.activeDispatchId === task.activeDispatchId)]);
}

export function FleetRedisSetMembers(props: DisclosureTask) {
  const { generation, task, epoch, readOnly } = props;
  const session = useObservedOwner(task.id, setOwner);
  const owner = fleet((s) => s.subscriptionId);
  const runnable = fleet((s) => databaseTask(task, s.capabilities) && active(s, props));
  if (!session.binding || !owner) return null;
  const key = JSON.stringify([session.binding, owner, generation, epoch, task.runId, task.id, task.revision,
    task.agentId, task.activeDispatchId, readOnly, runnable]);
  return <SetPanel key={key} {...props} owner={owner} runnable={runnable} current={session.current} />;
}

type Action = "list" | "review" | "refresh" | "cancel";

function SetPanel({ generation, task, epoch, owner, runnable, current }: DisclosureTask & {
  owner: string; runnable: boolean; current(): boolean;
}) {
  const t = useT();
  const { locale } = useLocale();
  const [receipts] = useState(createSelectionReceipts);
  const [history, setHistory] = useState<DatabaseRecord[]>();
  const [targets, setTargets] = useState<PublicSetTarget[]>([]);
  const [target, select] = useState<PublicSetTarget>();
  const [route, setRoute] = useState<DatabaseRoute>({ mode: "settings" });
  const [busy, setBusy] = useState<Action>();
  const [notice, setNotice] = useState<"invalid" | "dismissed">();
  const [closed, setClosed] = useState<string>();
  const mounted = useRef(false);
  const serial = useRef(0);
  const pending = useRef(false);
  const dialog = useRef<AbortController | null>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const review = useRef<HTMLButtonElement>(null);
  const first = useRef<HTMLInputElement>(null);
  const restore = useRef(false);
  const binding = { generation, taskId: task.id, dispatchId: task.activeDispatchId ?? null };
  const consent = useHashConsent(undefined, task, first, !!busy || !validDatabaseRoute(route), target);
  const live = history?.find((item) => item.dispatchId === binding.dispatchId && liveRecord(item));
  const ready = live?.state === "ready" ? live : undefined;
  const elapsed = useDeadline(ready?.expiresAtMs);
  const expired = !!ready && (elapsed || ready.operationId === closed);
  const previous = history?.some((item) => item.state === "ready" && item !== ready);
  const visible = history?.filter((item) => item.state !== "ready" || (item === ready && !expired));
  const mode = route.mode === "custom" ? "manual" : route.mode === "settings" ? "app" : "direct";

  function valid() {
    const state = fleet.getState();
    return mounted.current && current() && state.generation === generation && state.subscriptionId === owner
      && security(useVaultStore.getState(), epoch);
  }

  function clear() {
    consent.reset();
    setTargets([]);
    select(undefined);
    setRoute({ mode: "settings" });
  }

  function uncertain() {
    clear();
    setHistory(undefined);
    setNotice("invalid");
  }

  useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; serial.current++; dialog.current?.abort(); };
  }, []);

  useLayoutEffect(() => {
    if (ready && elapsed) setClosed(ready.operationId);
  }, [ready, elapsed]);

  useEffect(() => {
    if (busy || notice === "invalid" || (history && !live)) return;
    const id = ++serial.current;
    async function poll() {
      if (pending.current || !valid() || id !== serial.current) return;
      try {
        const rows = await receipts.history(binding);
        if (valid() && id === serial.current) setHistory(rows);
      } catch {
        if (valid() && id === serial.current) uncertain();
      }
    }
    const timer = history ? window.setTimeout(() => void poll(), 1400) : undefined;
    if (!history) void poll();
    return () => { window.clearTimeout(timer); };
  }, [history, busy, notice]);

  useEffect(() => {
    if (busy || !restore.current) return;
    restore.current = false;
    const field = notice === "dismissed" ? first.current : null;
    if (document.activeElement === document.body || (field && (document.activeElement === refresh.current
      || document.activeElement === review.current))) (field ?? refresh.current)?.focus({ preventScroll: true });
  }, [busy, notice, history]);

  async function approve(selected: PublicSetTarget) {
    const ticket = await reviewSet(binding, selected, route, owner);
    if (!valid()) return;
    const controller = new AbortController();
    dialog.current = controller;
    const timer = window.setTimeout(() => controller.abort(), Math.max(0, ticket.expiresAtMs - Date.now()));
    const server = endpoint(selected) + " · " + t(selected.environment === "test" ? "orchestration.dbTest" : "orchestration.dbDev");
    const via = route.mode === "custom" ? route.url
      : t(route.mode === "settings" ? "orchestration.usageProxySettings" : "orchestration.usageProxyDirect");
    let ok: boolean;
    try {
      ok = await confirmAppDialog({
        signal: controller.signal, title: t("orchestration.dbReview"), danger: true,
        confirmLabel: t("orchestration.redisSetConfirm"),
        message: t("orchestration.redisSetConsent", {
          server, route: via, agent: task.agentId, task: task.id, run: task.runId, dispatch: binding.dispatchId ?? "",
          key: selected.redis.keys[0], members: selected.redis.publicSet.members.join(", "), digest: selected.targetRef,
        }),
      });
    } finally {
      window.clearTimeout(timer);
      dialog.current = null;
    }
    if (!valid()) return;
    if (controller.signal.aborted || Date.now() >= ticket.expiresAtMs) throw new Error();
    if (ok) {
      clear();
      await receipts.start((prior) => startSetReceipt(binding, selected, route, owner, ticket.review, prior));
    } else {
      await decideSet(binding, selected, route, owner, ticket.review, false);
      if (valid()) setNotice("dismissed");
    }
  }

  async function act(kind: Action) {
    if (pending.current || !valid()) return;
    if ((kind === "list" || kind === "review") && (!runnable || !history || live)) return;
    if (kind === "review" && (!target || !consent.ready || !validDatabaseRoute(route))) return;
    if (kind === "cancel" && (!live || live.state === "cancelling" || expired)) return;
    pending.current = true;
    serial.current++;
    setBusy(kind);
    setNotice(undefined);
    consent.reset();
    try {
      if (kind === "list") {
        clear();
        const catalog = await readDatabaseCatalog(binding, redisSetAction);
        if (!valid()) return;
        if (!catalog.targets.every(validSetTarget)) throw new Error();
        setTargets(catalog.targets);
        setRoute(catalog.route);
      } else if (kind === "review" && target) {
        await approve(target);
      } else if (kind === "cancel" && live) {
        await receipts.cancel(binding, live.operationId);
      } else {
        clear();
      }
      if (!valid()) return;
      const rows = await receipts.history(binding);
      if (valid()) {
        if (rows.some((row) => row.dispatchId === binding.dispatchId && liveRecord(row))) clear();
        setHistory(rows);
      }
    } catch {
      if (valid()) uncertain();
    } finally {
      pending.current = false;
      if (mounted.current) {
        restore.current = true;
        setBusy(undefined);
      }
    }
  }

  const message = notice === "invalid" ? "orchestration.redisSetUnknown" : notice === "dismissed"
    ? "orchestration.redisSetDismissed" : expired ? "orchestration.dbCollectionEnded"
    : previous ? "orchestration.dbPriorCollection" : undefined;
  return <section data-testid="fleet-db-session" className="space-y-2 rounded border border-[var(--taomni-card-border)] p-3 text-xs">
    <h4 className="font-semibold">{t("orchestration.redisSetTitle")}</h4>
    <p className="text-[var(--taomni-text-muted)]">{t(runnable ? "orchestration.redisSetHint" : "orchestration.dbReadOnly")}</p>
    <div className="flex flex-wrap items-center gap-2">
      <Button ref={refresh} data-testid="fleet-db-refresh" disabled={!!busy} busy={busy === "refresh"}
        onClick={() => void act("refresh")}>{t("orchestration.dbRefresh")}</Button>
      {runnable && !live && <Button data-testid="fleet-db-list" disabled={!!busy || !history} busy={busy === "list"}
        onClick={() => void act("list")}>{t("orchestration.redisList")}</Button>}
      {live && live.state !== "cancelling" && !expired &&
        <Button variant="danger" data-testid="fleet-db-cancel" disabled={!!busy} busy={busy === "cancel"}
          onClick={() => void act("cancel")}>{t(ready ? "orchestration.dbWithdraw" : "orchestration.dbStop")}</Button>}
    </div>
    {message && <p role={notice === "invalid" ? "alert" : "status"} data-testid="fleet-db-notice">{t(message)}</p>}
    {runnable && !live && targets.length > 0 && <fieldset disabled={!!busy} className="min-w-0 space-y-2">
      <Picker targets={targets} selected={target} onChange={(ref) => {
        consent.reset();
        select(targets.find((row) => row.targetRef === ref));
      }} />
      {target && <>
        <dl className="space-y-1 break-all" data-testid="fleet-db-selection">
          <dt>{t("orchestration.dbServer")}</dt>
          <dd>{t(target.environment === "test" ? "orchestration.dbTest" : "orchestration.dbDev")} · {endpoint(target)}</dd>
          <dt>{t("orchestration.redisKeys")}</dt>
          <dd className="font-mono">{target.redis.keys[0]}</dd>
        </dl>
        <AcpProxyFields mode={mode} includeSession={false} testIdPrefix="fleet-db-route"
          proxyUrl={route.mode === "custom" ? route.url : ""} onChange={(patch) => {
            consent.reset();
            setRoute(patch.proxy_mode === "app" ? { mode: "settings" }
              : patch.proxy_mode === "direct" ? { mode: "direct" } : { mode: "custom", url: patch.proxy_url ?? "" });
          }} />
        {!validDatabaseRoute(route) && <p role="alert">{t("orchestration.dbRouteInvalid")}</p>}
        {consent.controls}
        <Button ref={review} data-testid="fleet-db-review" variant="primary" disabled={!!busy || !validDatabaseRoute(route) || !consent.ready}
          busy={busy === "review"} onClick={() => void act("review")}>{t("orchestration.dbReview")}</Button>
      </>}
    </fieldset>}
    <h5 className="font-medium">{t("orchestration.dbHistory")}</h5>
    {history?.length === 0 && <p>{t("orchestration.dbEmpty")}</p>}
    <ol className="space-y-2" data-testid="fleet-db-history">
      {visible?.map((row) => <li key={row.operationId} className="break-words">
        <span className="text-[var(--taomni-text-muted)]">{new Date(row.updatedAtMs).toLocaleString(locale)}</span>
        <p role={row === live ? "status" : undefined}>{t(row === ready && !runnable
          ? "orchestration.redisSetUnavailable" : states[row.state])}</p>
        {runnable && row === ready && <p>{t("orchestration.dbUntil", { time: new Date(row.expiresAtMs).toLocaleTimeString(locale) })}</p>}
        <p className="break-all font-mono">{row.dispatchId} · {row.operationId}</p>
      </li>)}
    </ol>
  </section>;
}
