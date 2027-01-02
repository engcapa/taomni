import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useLocale, useT } from "../../lib/i18n";
import { supportsDatabaseAgent } from "../../lib/orchestration/databaseActions";
import { remoteHistoryOwner } from "../../stores/remoteSessionOwner";
import { checkedCatalogHistory, createCatalogReceipts, requestCatalogCancellation } from "../../lib/orchestration/catalogReceipts";
import {
  databaseTask, liveRecord, sshTreeAction, validDatabaseRoute, type DatabaseRecord, type DatabaseRoute,
} from "../../lib/orchestration/databaseSession";
import {
  decideRemote, readRemoteCatalog, readRemoteHistory, remoteStatus, reviewRemote, startTree, type RemoteStart, type RemoteTarget, type TreeTarget,
} from "../../lib/orchestration/remoteSession";
import { operationApi } from "../../lib/orchestration/workerOperation";
import { useOrchestrationStore as fleet, type OrchestrationUiState } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { AcpProxyFields } from "../settings/AcpProxyFields";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";
import { endpoint, Picker } from "./FleetDatabaseTarget";
import { active, security, type DisclosureTask } from "./useDisclosureOwner";
import { useSshTreeContinuity, type SshTreeContinuity } from "./useSshTreeContinuity";

const { request } = operationApi("orchestration_remote_session");
type Action = "list" | "review" | "refresh" | "cancel";
const tree = (row: RemoteTarget): row is TreeTarget => row.engine === "ssh" && "expectedTree" in row.ssh;

// Preserve the original tree check on the latest start even when the first
// response already contains a terminal record. A different operation cannot
// stand in for its receipt on a later poll or explicit refresh.
function treeReceipts(continuity: SshTreeContinuity["history"]) {
  let expected: string | undefined;
  const receipts = createCatalogReceipts(async (binding) => {
    const stopVersion = continuity.stopVersion();
    const rows = await readRemoteHistory(binding);
    if (stopVersion !== continuity.stopVersion()) throw new Error();
    continuity.verify(binding, rows);
    if (expected && !rows.some((row) => row.operationId === expected && row.dispatchId === binding.dispatchId)) throw new Error();
    return rows;
  }, request);
  return {
    ...receipts,
    async start(revision: number, expiry: number, send: Parameters<typeof receipts.start>[0]) {
      expected = undefined;
      const opening = continuity.begin(revision, expiry);
      let timer: number | undefined;
      let start: RemoteStart | undefined;
      try {
        expected = await receipts.start(async (prior) => {
          // Core requires an unexpired review at creation and caps the
          // operation at 90 seconds. This bounds the wait, not the grant.
          const timeout = new Promise<never>((_, reject) => {
            const wait = Math.max(0, Math.min(150_000, expiry + 90_000 - Date.now()));
            timer = window.setTimeout(() => reject(new Error()), wait);
          });
          start = await Promise.race([send(prior), timeout]);
          return start;
        });
        if (!start || continuity.known(expected) || continuity.waiting() !== opening) throw new Error();
        continuity.settle(opening, start);
        return expected;
      } finally {
        window.clearTimeout(timer);
        continuity.settle(opening);
      }
    },
  };
}

// History is scoped to the original task, independently of access to
// the SSH catalog. Keep the same owner checks for the list and both dialogs.
// A sync failure or a competing operation retires an open decision even if
// the next render would again see the original state.
export function sshTreeOwner(state: OrchestrationUiState, taskId: string) {
  const task = state.tasks.find((row) => row.id === taskId);
  if (state.error !== null || !taskId || taskId.length > 128 || !task || task.planOnly
    || !task.requestedScope?.includes(sshTreeAction)
    || !supportsDatabaseAgent(task.agentId)) return null;
  const owner = remoteHistoryOwner(state, taskId);
  return owner && JSON.stringify([owner, task.operationId, task.baseCommit]);
}

type Props = DisclosureTask & { owner: string; currentOwner(): boolean };

// The task detail outlives refresh, disconnection and a temporary loss of
// tree permissions. A stand-alone panel has only its own mounted lifetime.
export function FleetSshTree({ panelKey, treeContinuity, ...props }: Props & {
  panelKey: string; treeContinuity?: SshTreeContinuity;
}) {
  const local = useSshTreeContinuity(treeContinuity ? undefined : props.task, props.generation, props.epoch);
  const continuity = treeContinuity ?? local;
  return continuity ? <TreePanel key={panelKey} {...props} continuity={continuity} /> : null;
}

function TreePanel(props: Props & { continuity: SshTreeContinuity }) {
  const source = props.continuity;
  const { generation, task, epoch, owner, currentOwner } = props;
  const t = useT();
  const { locale } = useLocale();
  const permitted = fleet((s) => databaseTask(task, s.capabilities));
  const runnable = fleet((s) => active(s, props)) && permitted;
  const binding = { generation, taskId: task.id, dispatchId: task.activeDispatchId ?? null };
  const [receipts] = useState(() => treeReceipts(source.history));
  const opening = useSyncExternalStore(source.history.subscribe, source.history.waiting);
  const stopVersion = useSyncExternalStore(source.history.subscribe, source.history.stopVersion);
  const [unverified, setUnverified] = useState<DatabaseRecord[]>();
  const [history, setHistory] = useState<DatabaseRecord[]>();
  const [targets, setTargets] = useState<TreeTarget[]>([]);
  const [target, select] = useState<TreeTarget>();
  const [route, setRoute] = useState<DatabaseRoute>({ mode: "settings" });
  const [busy, setBusy] = useState<Action>();
  const [notice, setNotice] = useState<"invalid" | "dismissed">();
  const [revision, setRevision] = useState(0);
  const [closed, setClosed] = useState<string>();
  const [opened, setOpened] = useState<{ operationId: string; subtree: boolean }>();
  const mounted = useRef(false);
  const serial = useRef(0);
  const pending = useRef(false);
  const dialog = useRef<AbortController | null>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const review = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const display = opening ? unverified ?? history : history;
  const live = display?.find((row) => row.dispatchId === binding.dispatchId && liveRecord(row));
  const elapsed = useDeadline(live?.expiresAtMs);
  const known = live && source.history.known(live.operationId);
  const expired = !!live && (elapsed || known?.expired || closed === live.operationId);
  const stopping = known?.revision === source.revision ? known.stopping?.phase : undefined;
  const authorized = !opening && !stopping && !known?.cancelled && runnable && live && !expired && known?.revision === source.revision
    && (!opened || opened.operationId === live.operationId);
  const previous = display?.some((row) => row.state === "ready" && row !== live);
  const visible = display?.filter((row) => row.state !== "ready" || row === live);
  const mode = route.mode === "custom" ? "manual" : route.mode === "settings" ? "app" : "direct";

  function valid(write = false) {
    const state = fleet.getState();
    const original = state.tasks.find((row) => row.id === task.id);
    return mounted.current && currentOwner() && state.generation === generation && state.subscriptionId === owner
      && security(useVaultStore.getState(), epoch) && !!original
      && original.runId === task.runId && original.agentId === task.agentId
      && original.createdAtMs === task.createdAtMs && original.revision === task.revision
      && original.activeDispatchId === task.activeDispatchId
      && (!write || (runnable && databaseTask(original, state.capabilities) && active(state, { ...props, task: original })));
  }

  function clear() {
    setTargets([]);
    select(undefined);
    setRoute({ mode: "settings" });
  }

  function uncertain() {
    clear();
    setHistory(undefined);
    setNotice("invalid");
  }

  function accept(rows: DatabaseRecord[]) {
    const current = rows.find((row) => row.dispatchId === binding.dispatchId && liveRecord(row));
    source.history.confirmed(source.revision, binding, rows);
    if (current) clear();
    setHistory(rows);
    return current;
  }

  useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; serial.current++; dialog.current?.abort(); };
  }, []);

  useLayoutEffect(() => {
    if (!opening && live && elapsed) {
      if (known) known.expired = true;
      setClosed(live.operationId);
    }
  }, [opening, live, known, elapsed]);

  useEffect(() => {
    if (notice === "invalid") return;
    const id = serial.current;
    let stopped = false;
    let timer: number | undefined;
    const current = () => !stopped && !pending.current && id === serial.current && valid()
      && opening === source.history.waiting() && stopVersion === source.history.stopVersion();
    async function poll() {
      if (!current()) return;
      try {
        if (opening) {
          // A remounted panel may see the row before the original start
          // reply. Display it read-only and do not commit it as evidence.
          const rows = await readRemoteHistory(binding);
          if (!current()) return;
          checkedCatalogHistory(binding, rows, []);
          source.history.verify(binding, rows);
          setUnverified(rows);
          return;
        }
        const rows = await receipts.history(binding);
        if (!current()) return;
        if (accept(rows)) timer = window.setTimeout(() => void poll(), 1400);
      } catch {
        if (current()) {
          if (opening) setUnverified(undefined);
          else uncertain();
        }
      }
    }
    void poll();
    return () => { stopped = true; window.clearTimeout(timer); };
  }, [opening, revision, stopVersion]);

  useEffect(() => {
    if (busy || !revision) return;
    const back = notice === "dismissed" ? review.current : null;
    if (document.activeElement === document.body || (back && document.activeElement === refresh.current)) {
      (back ?? refresh.current)?.focus({ preventScroll: true });
    }
  }, [busy, notice, revision]);

  async function approve(selected: TreeTarget) {
    const ticket = await reviewRemote(binding, selected, route, sshTreeAction, owner);
    if (!valid(true)) return;
    const controller = new AbortController();
    dialog.current = controller;
    const timer = window.setTimeout(() => controller.abort(), Math.max(0, ticket.expiresAtMs - Date.now()));
    const server = endpoint(selected) + " · " + t(selected.environment === "test" ? "orchestration.dbTest" : "orchestration.dbDev");
    const via = route.mode === "custom" ? route.url
      : t(route.mode === "settings" ? "orchestration.usageProxySettings" : "orchestration.usageProxyDirect");
    const { expectedTree: oid, treeDirectory: directory } = selected.ssh;
    const common = { server, route: via, agent: task.agentId, task: task.id, run: task.runId, dispatch: binding.dispatchId ?? "", oid };
    const inTime = () => !controller.signal.aborted && Date.now() < ticket.expiresAtMs;
    let ok = false;
    try {
      const checked = !ticket.hostChanged || await confirmAppDialog({
        signal: controller.signal, title: t("orchestration.remoteKeyChanged"), danger: true,
        message: t("orchestration.remoteKeyMessage", { server }), confirmLabel: t("orchestration.remoteKeyChecked"),
      });
      if (checked && valid(true) && inTime()) {
        ok = await confirmAppDialog({
          signal: controller.signal, title: t("orchestration.dbReview"), danger: true,
          message: directory ? t("orchestration.sshSubtreeConsent", { ...common, directory }) : t("orchestration.sshTreeConsent", common),
          confirmLabel: t("orchestration.sshTreeConfirm"),
        });
      }
    } finally {
      window.clearTimeout(timer);
      dialog.current = null;
    }
    if (!valid(true)) return;
    if (!inTime()) throw new Error();
    if (!ok) {
      await decideRemote(binding, ticket.review, false);
      if (valid(true)) setNotice("dismissed");
      return;
    }
    clear();
    setOpened(undefined);
    setUnverified(undefined);
    const operationId = await receipts.start(source.revision, ticket.expiresAtMs,
      (prior) => startTree(binding, ticket.review, selected, owner, ticket.hostChanged, prior));
    if (valid(true)) {
      setOpened({ operationId, subtree: directory !== undefined });
    }
  }

  async function act(kind: Action) {
    if (pending.current || !valid(kind !== "refresh")) return;
    if (source.history.waiting()) {
      if (kind === "refresh") setRevision((n) => n + 1);
      return;
    }
    if ((kind === "list" || kind === "review") && (!history || live)) return;
    if (kind === "review" && (!target || !validDatabaseRoute(route))) return;
    // Core revalidates the tree approval and deadline even for a read in progress.
    if (kind === "cancel") {
      if (!authorized || !live || live.state === "cancelling") return;
      if (Date.now() >= live.expiresAtMs) {
        if (known) known.expired = true;
        setClosed(live.operationId);
        return;
      }
      const finish = source.history.beginStop(source.revision, live);
      if (!finish) return;
      serial.current++;
      setNotice(undefined);
      if (document.activeElement === cancel.current) refresh.current?.focus({ preventScroll: true });
      // Do not serialize local history behind an unacknowledged mutation.
      // A response may outlive the panel, but not its original subscription.
      try {
        const status = await requestCatalogCancellation(binding, live.operationId, request);
        finish(source.current() ? status : undefined);
      } catch (error) {
        finish(undefined, source.current() && error === "orch.error.sessionReadUnavailable");
      }
      return;
    }
    pending.current = true;
    serial.current++;
    setBusy(kind);
    setNotice(undefined);
    try {
      if (kind === "list") {
        clear();
        const list = await readRemoteCatalog(binding, sshTreeAction);
        if (!valid(true)) return;
        if (!list.targets.every(tree)) throw new Error();
        setTargets(list.targets);
        setRoute(list.route);
      } else if (kind === "review" && target) {
        await approve(target);
      } else {
        clear();
      }
      if (!valid()) return;
      const rows = await receipts.history(binding);
      if (valid() && stopVersion === source.history.stopVersion()) accept(rows);
    } catch {
      if (valid() && stopVersion === source.history.stopVersion()) uncertain();
    } finally {
      pending.current = false;
      if (mounted.current) {
        setBusy(undefined);
        setRevision((n) => n + 1);
      }
    }
  }

  function status(row: DatabaseRecord) {
    if (row.state === "consumed") return "orchestration.sshTreeConsumed";
    if (row === live && !authorized) return "orchestration.sshTreeUnavailable";
    if (row.state !== "ready") return remoteStatus(row.state);
    // A history row carries neither the original subscriber nor the path.
    if (row.operationId !== opened?.operationId) return "orchestration.sshTreePending";
    return opened.subtree ? "orchestration.sshSubtreeReady" : "orchestration.sshTreeReady";
  }

  const message = opening ? "orchestration.sshTreeStarting"
    : notice === "invalid" ? "orchestration.sshTreeUnconfirmed" : notice === "dismissed"
    ? "orchestration.sshTreeDismissed" : expired ? "orchestration.sshTreeExpired"
    : stopping === "pending" ? "orchestration.sshTreeStopping"
    : stopping === "unknown" ? "orchestration.sshTreeStopUnknown"
    : previous ? "orchestration.dbPriorCollection" : undefined;
  return <section data-testid="fleet-db-session" className="space-y-2 rounded border border-[var(--taomni-card-border)] p-3 text-xs">
    <h4 className="font-semibold">{t("orchestration.sshTreeTitle")}</h4>
    <p className="text-[var(--taomni-text-muted)]">{t(!permitted ? "orchestration.sshTreeHistoryOnly"
      : runnable ? "orchestration.remoteSessionHint" : "orchestration.dbReadOnly")}</p>
    <div className="flex flex-wrap items-center gap-2">
      <Button ref={refresh} data-testid="fleet-db-refresh" disabled={!!busy} busy={busy === "refresh"}
        onClick={() => void act("refresh")}>{t("orchestration.dbRefresh")}</Button>
      {runnable && !live && <Button data-testid="fleet-db-list" disabled={!!busy || !history || !!opening} busy={busy === "list"}
        onClick={() => void act("list")}>{t("orchestration.remoteList")}</Button>}
      {authorized && live && live.state !== "cancelling" &&
        <Button ref={cancel} variant="danger" data-testid="fleet-db-cancel" disabled={!!busy}
          onClick={() => void act("cancel")}>{t(live.state === "ready" ? "orchestration.dbWithdraw" : "orchestration.dbStop")}</Button>}
    </div>
    {message && <p role={notice === "invalid" || stopping === "unknown" ? "alert" : "status"} data-testid="fleet-db-notice">{t(message)}</p>}
    {runnable && !live && targets.length > 0 && <fieldset disabled={!!busy} className="min-w-0 space-y-2">
      <Picker targets={targets} selected={target} onChange={(ref) => select(targets.find((row) => row.targetRef === ref))} />
      {target && <>
        <dl className="space-y-1 break-all" data-testid="fleet-db-selection">
          <dt>{t("orchestration.dbServer")}</dt>
          <dd>{t(target.environment === "test" ? "orchestration.dbTest" : "orchestration.dbDev")} · {endpoint(target)}</dd>
          {target.ssh.treeDirectory && <>
            <dt>{t("orchestration.remoteTreeDirectory")}</dt>
            <dd data-testid="fleet-remote-directory" className="break-all font-mono">{target.ssh.treeDirectory}</dd>
          </>}
          <dt>{t("orchestration.remoteTreeExpected")}</dt>
          <dd data-testid="fleet-remote-pin" className="break-all font-mono">{target.ssh.expectedTree}</dd>
        </dl>
        <AcpProxyFields mode={mode} includeSession={false} testIdPrefix="fleet-db-route"
          proxyUrl={route.mode === "custom" ? route.url : ""} onChange={(patch) => {
            setRoute(patch.proxy_mode === "app" ? { mode: "settings" }
              : patch.proxy_mode === "direct" ? { mode: "direct" } : { mode: "custom", url: patch.proxy_url ?? "" });
          }} />
        {!validDatabaseRoute(route) && <p role="alert">{t("orchestration.dbRouteInvalid")}</p>}
        <Button ref={review} data-testid="fleet-db-review" variant="primary" disabled={!!busy || !validDatabaseRoute(route)}
          busy={busy === "review"} onClick={() => void act("review")}>{t("orchestration.dbReview")}</Button>
      </>}
    </fieldset>}
    <h5 className="font-medium">{t("orchestration.dbHistory")}</h5>
    {display?.length === 0 && <p>{t("orchestration.dbEmpty")}</p>}
    <ol className="space-y-2" data-testid="fleet-db-history">
      {visible?.map((row) => <li key={row.operationId} className="break-words">
        <span className="text-[var(--taomni-text-muted)]">{new Date(row.updatedAtMs).toLocaleString(locale)}</span>
        <p role={row === live ? "status" : undefined}>{t(status(row))}</p>
        {row === live && authorized && row.state === "ready" &&
          <p>{t(row.operationId === opened?.operationId ? "orchestration.dbUntil" : "orchestration.sshTreeRecordedDeadline",
            { time: new Date(row.expiresAtMs).toLocaleTimeString(locale) })}</p>}
        <p className="break-all font-mono">{row.dispatchId} · {row.operationId}</p>
      </li>)}
    </ol>
  </section>;
}
