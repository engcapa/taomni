import { useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import {
  databaseTask, healthAction, selectedDatabase, validDatabaseRoute, type DatabaseRecord, type DatabaseRoute,
} from "../../lib/orchestration/databaseSession";
import {
  discoverHealth, dismissHealth, healthStatus, readHealth, reviewHealth, startHealth, stopHealth,
  type Binding, type HealthLease, type HealthTarget,
} from "../../lib/orchestration/healthTunnel";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { remoteStatus } from "../../lib/orchestration/remoteSession";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { AcpProxyFields } from "../settings/AcpProxyFields";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";

interface Props {
  task: OrchestrationTask;
  generation: string;
  epoch: number;
  readOnly: boolean;
  subscriber: string;
  currentOwner: () => boolean;
}
type Status = { history: DatabaseRecord[]; row?: DatabaseRecord; lease?: HealthLease };
type Intent = "refresh" | "list" | "start" | "read" | "stop";
type Notice = "unknown" | "cancelled" | "failed" | "sent";
const address = (t: HealthTarget) => t.principal + "@" + (t.host.includes(":") ? "[" + t.host + "]" : t.host) + ":" + t.port;
const states = {
  starting: "orchestration.healthConnecting", listening: "orchestration.healthListening",
  reading: "orchestration.healthReading", closed: "orchestration.healthClosed",
} as const;

export function FleetHealthTunnel({ generation, task, subscriber, epoch, readOnly, currentOwner }: Props) {
  const t = useT();
  const [status, setStatus] = useState<Status>();
  const [busy, setBusy] = useState<Intent>();
  const [notice, setNotice] = useState<Notice>();
  const [targets, setTargets] = useState<HealthTarget[]>();
  const [selected, select] = useState("");
  const [route, setRoute] = useState<DatabaseRoute>({ mode: "settings" });
  const [agree, setAgree] = useState(false);
  const sequence = useRef(0);
  const previous = useRef<{ operationId: string; targetRef: string; expiresAtMs: number } | undefined>(undefined);
  const active = useRef(false);
  const sending = useRef(false);
  const polling = useRef(false);
  const dialog = useRef<AbortController | null>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const start = useRef<HTMLButtonElement>(null);
  const choice = useRef<HTMLSelectElement>(null);
  const focus = useRef<"start" | "refresh" | "choice">("refresh");
  const { row, lease } = status ?? {};
  const expired = useDeadline(row?.expiresAtMs);
  const binding: Binding = { generation, subscriber, taskId: task.id, dispatchId: task.activeDispatchId ?? null };
  const target = targets?.find((item) => item.targetRef === selected);
  const allowed = !readOnly && !!binding.dispatchId && task.state === "running" && task.dispatchState === "active";
  const lockedOut = notice === "unknown" || notice === "failed";

  function live(id: number) {
    const fleet = useOrchestrationStore.getState();
    const vault = useVaultStore.getState();
    const current = fleet.tasks.find((item) => item.id === task.id);
    return active.current && currentOwner() && id === sequence.current && allowed && !document.hidden
      && vault.state === "unlocked" && !vault.transitionPending && !vault.requiresUnlock && vault.securityEpoch === epoch
      && fleet.connected && fleet.windowLabel === "main" && fleet.subscriptionId === subscriber && fleet.generation === generation
      && !!current && current.runId === task.runId && current.revision === task.revision && current.agentId === task.agentId
      && current.activeDispatchId === binding.dispatchId && !current.planOnly && current.state === "running"
      && current.dispatchState === "active" && databaseTask(current, fleet.capabilities)
      && selectedDatabase(current.requestedScope) === healthAction && fleet.runs.some((r) => r.id === task.runId && r.state === "active");
  }

  function clear() {
    setAgree(false);
    setTargets(undefined);
    select("");
    setRoute({ mode: "settings" });
  }

  // Polling is read-only. A refresh never signs a second command or replaces
  // a newer review. Losing focus while deciding discards this approval.
  useLayoutEffect(() => {
    active.current = true;
    const reset = () => {
      sequence.current++;
      dialog.current?.abort();
      dialog.current = null;
      sending.current = false;
      polling.current = false;
    };
    const visibility = () => {
      if (document.hidden) {
        reset();
        clear();
        setBusy(undefined);
        setStatus(undefined);
        setNotice("unknown");
      }
    };
    document.addEventListener("visibilitychange", visibility);
    if (allowed) void act("refresh", true);
    return () => {
      active.current = false;
      reset();
      document.removeEventListener("visibilitychange", visibility);
    };
  }, [task.revision, allowed]);

  useLayoutEffect(() => {
    if (!row || busy || lockedOut || !allowed) return;
    const handle = window.setTimeout(() => void act("refresh", true), expired ? 900 : 1500);
    return () => window.clearTimeout(handle);
  }, [status, busy, lockedOut, expired, allowed]);

  useLayoutEffect(() => {
    if (busy) return;
    const next = focus.current;
    if (next === "choice") choice.current?.focus({ preventScroll: true });
    else if (next === "start" && start.current?.isConnected) start.current.focus({ preventScroll: true });
    else if (notice && refresh.current) refresh.current.focus({ preventScroll: true });
    focus.current = "refresh";
  }, [busy, notice]);

  async function act(intent: Intent, passive = false) {
    if ((sending.current && (passive || !polling.current)) || !live(sequence.current)
      || (intent !== "refresh" && intent !== "stop" && lockedOut)) return;
    const id = ++sequence.current;
    sending.current = true;
    polling.current = passive;
    let submitted = false;
    let pendingReview: string | undefined;
    let opened: Awaited<ReturnType<typeof startHealth>> | undefined;
    if (!passive) setBusy(intent);
    const timeout = window.setTimeout(() => {
      if (!live(id)) return;
      sequence.current++;
      dialog.current?.abort();
      dialog.current = null;
      sending.current = false;
      polling.current = false;
      setBusy(undefined);
      clear();
      setStatus((old) => old?.row ? { history: old.history, row: old.row } : undefined);
      setNotice(submitted ? "unknown" : "failed");
    }, 60_000);
    try {
      if (intent === "list") {
        if (row) return;
        clear();
        const result = await discoverHealth(binding);
        if (live(id)) {
          setRoute(result.route);
          setTargets(result.targets);
          setNotice(undefined);
          focus.current = "choice";
        }
        return;
      }
      if (intent === "start") {
        if (row || !target || !agree || !validDatabaseRoute(route)) return;
        const approval = await reviewHealth(binding, target, route);
        pendingReview = approval.review;
        if (!live(id)) return;
        const via = route.mode === "custom" ? route.url
          : t(route.mode === "settings" ? "orchestration.usageProxySettings" : "orchestration.usageProxyDirect");
        const server = address(target) + " · " + target.environment + "\n" + target.ssh.hostKeySha256;
        const controller = new AbortController();
        dialog.current = controller;
        const valid = () => live(id) && !controller.signal.aborted && Date.now() < approval.expiresAtMs;
        const ack = !approval.hostChanged || await confirmAppDialog({
          signal: controller.signal, title: t("orchestration.remoteKeyChanged"),
          message: t("orchestration.remoteKeyMessage", { server }), danger: true,
          confirmLabel: t("orchestration.remoteKeyChecked"),
        });
        const accepted = ack && valid() && await confirmAppDialog({
          title: t("orchestration.healthTitle"), signal: controller.signal, danger: true,
          confirmLabel: t("orchestration.healthStart"), message: t("orchestration.healthDecision", {
            server, route: via, task: task.id, agent: task.agentId, dispatch: binding.dispatchId!, target: target.targetRef,
          }),
        });
        if (!accepted || !valid()) {
          if (live(id)) {
            setNotice("cancelled");
            focus.current = "start";
          }
          return;
        }
        pendingReview = undefined;
        submitted = true;
        clear();
        opened = await startHealth(binding, approval);
        if (live(id)) previous.current = opened;
      } else if (intent === "read") {
        if (!lease || lease.state !== "listening" || row?.state !== "reading" || expired) return;
        submitted = true;
        await readHealth(binding, lease);
      } else if (intent === "stop") {
        if (!row || row.state === "cancelling" || expired) return;
        submitted = true;
        await stopHealth(binding, row.operationId);
      }
      if (!live(id)) return;
      const current = await healthStatus(binding);
      if (!live(id)) return;
      if (opened && (!current.history.some((item) => item.operationId === opened!.operationId
        && item.expiresAtMs === opened!.expiresAtMs && item.dispatchId === binding.dispatchId)
        || (current.lease && current.lease.targetRef !== opened.targetRef))) throw new Error();
      const expected = previous.current;
      if (current.lease && expected && expected.operationId === current.lease.operationId
        && (expected.targetRef !== current.lease.targetRef || expected.expiresAtMs !== current.lease.expiresAtMs)) throw new Error();
      if (current.lease) previous.current = current.lease;
      if (intent === "read" && current.lease?.state === "listening") throw new Error();
      if (current.row) clear();
      setStatus(current);
      if (!passive || submitted || !current.row) setNotice(submitted ? "sent" : undefined);
    } catch {
      if (live(id)) {
        clear();
        setStatus((old) => old?.row ? { history: old.history, row: old.row } : undefined);
        setNotice(submitted ? "unknown" : "failed");
      }
    } finally {
      window.clearTimeout(timeout);
      if (pendingReview) void dismissHealth(binding, pendingReview).catch(() => {});
      if (id === sequence.current) {
        dialog.current = null;
        sending.current = false;
        polling.current = false;
        if (!passive) setBusy(undefined);
      }
    }
  }

  const mode = route.mode === "custom" ? "manual" : route.mode === "settings" ? "app" : "direct";
  if (!allowed) return <p data-testid="fleet-health-offline">{t("orchestration.healthInactive")}</p>;
  return <section className="space-y-2 break-words text-xs" data-testid="fleet-health-panel" aria-busy={!!busy}>
    <h4 className="font-medium">{t("orchestration.healthTitle")}</h4>
    <p>{t("orchestration.healthHint")}</p>
    <div className="flex flex-wrap gap-2">
      <Button ref={refresh} disabled={!!busy} data-testid="fleet-health-refresh" onClick={() => void act("refresh")}>
        {t("orchestration.refresh")}
      </Button>
      {status && !row && !lockedOut && <Button disabled={!!busy} data-testid="fleet-health-list"
        onClick={() => void act("list")}>{t("orchestration.remoteList")}</Button>}
    </div>
    {notice && <p role={lockedOut ? "alert" : "status"} data-testid="fleet-health-notice">
      {t(notice === "unknown" ? "orchestration.healthUnknown" : notice === "cancelled" ? "orchestration.healthCancelled"
        : notice === "failed" ? "orchestration.healthFailure" : "orchestration.healthSent")}
    </p>}
    {targets && !targets.length && <p>{t("orchestration.dbEmpty")}</p>}
    {targets && targets.length > 0 && !row && <fieldset className="space-y-2" disabled={!!busy}>
      <label className="block">{t("orchestration.remoteChoose")}
        <select className="taomni-input w-full" ref={choice} data-testid="fleet-health-target" value={selected}
          onChange={(e) => { select(e.target.value); setAgree(false); setNotice(undefined); }}>
          <option value="">{t("orchestration.remoteChoose")}</option>
          {targets.map((item) => <option key={item.targetRef} value={item.targetRef}>{item.id} · {address(item)}</option>)}
        </select>
      </label>
      {target && <>
        <p className="break-all font-mono" data-testid="fleet-health-identity">
          {address(target)} · {target.environment} · {target.ssh.hostKeySha256} · {target.targetRef}
        </p>
        <AcpProxyFields mode={mode} includeSession={false} testIdPrefix="fleet-health-route"
          proxyUrl={route.mode === "custom" ? route.url : ""} onChange={(patch) => {
            setAgree(false);
            if (patch.proxy_mode === "app") setRoute({ mode: "settings" });
            else if (patch.proxy_mode === "direct") setRoute({ mode: "direct" });
            else setRoute({ mode: "custom", url: patch.proxy_url ?? "" });
          }} />
        {!validDatabaseRoute(route) && <p role="alert">{t("orchestration.dbRouteInvalid")}</p>}
        <label className="flex min-h-6 items-start gap-2">
          <input type="checkbox" className="taomni-checkbox" data-testid="fleet-health-agree" checked={agree}
            disabled={!!busy || !validDatabaseRoute(route)} onChange={(e) => setAgree(e.target.checked)} />
          {t("orchestration.healthConsent", { agent: task.agentId, task: task.id })}
        </label>
        <Button ref={start} disabled={!!busy || !agree || !validDatabaseRoute(route)} data-testid="fleet-health-start"
          onClick={() => void act("start")}>{t("orchestration.healthReview")}</Button>
      </>}
    </fieldset>}
    {row && <div className="space-y-2" data-testid="fleet-health-current">
      <p role="status">{t(expired ? "orchestration.healthExpired" : lease ? states[lease.state] : row.state === "cancelling" ? "orchestration.healthStopping" : "orchestration.healthFailure")}</p>
      <p className="break-all font-mono">{row.operationId} · {new Date(row.expiresAtMs).toISOString()}</p>
      {lease && <p className="break-all font-mono" data-testid="fleet-health-bound">
        {lease.port && "127.0.0.1:" + lease.port + " · "}{lease.targetRef}
      </p>}
      <div className="flex flex-wrap gap-2">
        {lease?.state === "listening" && row.state === "reading" && <Button data-testid="fleet-health-read"
          disabled={!!busy || expired} onClick={() => void act("read")}>{t("orchestration.healthRead")}</Button>}
        <Button data-testid="fleet-health-stop" disabled={!!busy || expired || row.state === "cancelling"}
          onClick={() => void act("stop")}>{t(row.state === "ready" ? "orchestration.healthWithdraw" : "orchestration.healthStop")}</Button>
      </div>
    </div>}
    <ol className="space-y-1" data-testid="fleet-health-history">
      {status?.history.map((entry) => <li key={entry.operationId}>
        {entry.operationId} · {t(remoteStatus(entry.state))}
      </li>)}
    </ol>
  </section>;
}
