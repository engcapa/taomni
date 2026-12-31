import { useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  cancelDatabase, databaseTask, liveRecord, selectedDatabase, validDatabaseRoute,
  type DatabaseBinding, type DatabaseRecord, type DatabaseRoute, type MariaTarget, type PanweiTarget, type ClickhouseTarget, type StarrocksTarget, type TrinoTarget,
  type PublicScoresTarget, type redisScoresAction,
  type PrestoTarget, type SqlserverTarget, type OracleTarget, type HbaseFlagsTarget, type PgStatsTarget,
  type objectPathsAction, type pgStatsAction, type mariaAction, type panweiAction, type clickhouseAction, type starrocksAction, type trinoAction, type prestoAction, type sqlserverAction, type oracleAction, type hbaseFlagsAction,
} from "../../lib/orchestration/databaseSession";
import type { ObjectPathsTarget } from "../../lib/orchestration/storageSession";
import { selectionHistory, type Selection, type SelectionTicket } from "../../lib/orchestration/catalogSelection";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { active, security, type DisclosureTask } from "./useDisclosureOwner";
import { useDeadline } from "./FleetApproval";

export type SelectionProps = DisclosureTask & { owner: string };
type Projection = typeof redisScoresAction | typeof objectPathsAction | typeof pgStatsAction | typeof mariaAction | typeof panweiAction | typeof clickhouseAction | typeof starrocksAction | typeof trinoAction | typeof prestoAction | typeof sqlserverAction | typeof oracleAction | typeof hbaseFlagsAction;
export interface Authority<T> {
  action: Projection;
  history?(binding: DatabaseBinding): Promise<DatabaseRecord[]>;
  cancel?(binding: DatabaseBinding, operationId: string): Promise<void>;
  members?(target: T): readonly string[];
  list(binding: DatabaseBinding): Promise<{ targets: T[]; route: DatabaseRoute }>;
  prepare(scope: Selection<T>): Promise<SelectionTicket>;
  discard(ticket: SelectionTicket): Promise<void>;
  bindReader?(scope: Selection<T>, ticket: SelectionTicket, token: string): Promise<void>;
  start(scope: Selection<T>, ticket: SelectionTicket, checks: {
    exactAuthority: boolean;
    exactProjection: boolean;
    approvedNames?: readonly string[];
  }): Promise<string>;
}
type Action = "refresh" | "list" | "review" | "bind" | "start" | "cancel";
type Notice = "lost" | "unknown" | "changed" | "dismissed" | "expired";
type Focus = "refresh" | "list" | "picker" | "dismiss";

function subscription(s: ReturnType<typeof fleet.getState>, { generation, task }: DisclosureTask, action: Projection) {
  const selected = s.tasks.filter((row) => row.id === task.id);
  const row = selected[0];
  return s.connected && !s.loading && !s.error && s.windowLabel === "main" && s.generation === generation
    && s.selectedTaskId === task.id && selected.length === 1 && row && !row.planOnly
    && row.agentId === task.agentId && row.runId === task.runId && row.revision === task.revision
    && row.slotHeld === task.slotHeld && row.activeDispatchId === task.activeDispatchId
    && row.state === task.state && row.dispatchState === task.dispatchState && row.operationId === task.operationId
    && databaseTask(row, s.capabilities) && selectedDatabase(row.requestedScope) === action
    ? s.subscriptionId : null;
}

export function useSelectionOwner(props: DisclosureTask, action: Projection) {
  const owner = fleet((s) => subscription(s, props, action));
  const unlocked = vault((s) => security(s, props.epoch));
  const runnable = fleet((s) => active(s, props));
  return { owner: unlocked ? owner : null, runnable };
}

export function useCatalogSelection<T extends PublicScoresTarget | MariaTarget | PanweiTarget | ClickhouseTarget | StarrocksTarget | TrinoTarget | PrestoTarget | SqlserverTarget | OracleTarget | HbaseFlagsTarget | PgStatsTarget | ObjectPathsTarget>(props: SelectionProps, api: Authority<T>) {
  const { owner, generation, task, epoch } = props;
  const binding = { generation, taskId: task.id, dispatchId: task.activeDispatchId ?? null };
  const [history, setHistory] = useState<DatabaseRecord[]>();
  const [catalog, setCatalog] = useState<T[]>([]);
  const [target, setTarget] = useState<T>();
  const [route, setRoute] = useState<DatabaseRoute>({ mode: "settings" });
  const [ticket, setTicket] = useState<SelectionTicket>();
  const readHistory = api.history ?? selectionHistory;
  const [approved, setApproved] = useState<ReadonlySet<string>>(() => new Set<string>());
  const names = target && api.members ? api.members(target) : undefined;
  const membersReady = !api.members || (!!names?.length && approved.size === names.length
    && names.every((name) => approved.has(name)));
  const [exactAuthority, checkAuthority] = useState(false);
  const [exactProjection, checkProjection] = useState(false);
  const [focus, setFocus] = useState<Focus>();
  const [busy, setBusy] = useState<Action>();
  const [readerSaved, setReaderSaved] = useState(false);
  const [notice, setNotice] = useState<Notice>();
  const pending = useRef<Action | undefined>(undefined);
  const reviewing = useRef<SelectionTicket | undefined>(undefined);
  const editing = useRef(false);
  const mounted = useRef(false);
  const serial = useRef(0);
  const live = history?.find((item) => item.dispatchId === binding.dispatchId && liveRecord(item));
  const expired = useDeadline(ticket?.expiresAtMs);
  const ready = !!target && !!ticket && !ticket.needsOracleReader && !ticket.needsFlagsReader && !expired && exactAuthority && exactProjection && membersReady;

  function current(id: number, authorize = false) {
    const now = fleet.getState();
    return mounted.current && serial.current === id && subscription(now, props, api.action) === owner
      && security(vault.getState(), epoch) && (!authorize || (!document.hidden && active(now, props)));
  }

  function clear() {
    const review = reviewing.current;
    reviewing.current = undefined;
    editing.current = false;
    if (review) void api.discard(review).catch(() => undefined);
    setTicket(undefined);
    setCatalog([]);
    setRoute({ mode: "settings" });
    setTarget(undefined);
    if (api.members) setApproved(new Set<string>());
    checkAuthority(false);
    checkProjection(false);
  }

  function close(reason: Notice = "dismissed") {
    const sent = pending.current === "start" || pending.current === "bind" || pending.current === "cancel";
    if (!mounted.current || (reason === "dismissed" && sent)) return;
    serial.current++;
    pending.current = undefined;
    clear();
    if (sent) setHistory(undefined);
    setNotice(sent ? "unknown" : reason);
    setFocus(sent ? "refresh" : "list");
    setBusy(undefined);
  }

  useLayoutEffect(() => {
    mounted.current = true;
    // A revoke followed by a regrant in the same React batch must not
    // leave the earlier approval live for a different subscription.
    const changed = () => {
      if (editing.current && !current(serial.current, true)) close("changed");
    };
    const unsubscribe = fleet.subscribe(changed);
    const stopVault = vault.subscribe(changed);
    document.addEventListener("visibilitychange", changed);
    return () => {
      unsubscribe();
      stopVault();
      document.removeEventListener("visibilitychange", changed);
      mounted.current = false;
      serial.current++;
      const original = reviewing.current;
      if (original) void api.discard(original).catch(() => undefined);
    };
  }, []);

  useLayoutEffect(() => {
    if (ticket && expired && pending.current !== "start" && pending.current !== "bind") close("expired");
  }, [ticket, expired]);

  useEffect(() => {
    if (busy || catalog.length || (history && !live) || (!history && notice)) return;
    let stopped = false;
    const id = serial.current;
    async function poll() {
      if (stopped || !current(id)) return;
      try {
        const items = await readHistory(binding);
        if (!stopped && current(id)) setHistory(items);
      } catch {
        if (stopped || !current(id)) return;
        setNotice("lost");
        setHistory(undefined);
      }
    }
    const timer = history ? window.setTimeout(() => void poll(), 1400) : undefined;
    if (!history) void poll();
    return () => { stopped = true; window.clearTimeout(timer); };
  }, [history, live, busy, catalog, notice]);

  async function act(kind: Action, token?: string) {
    const authorizing = kind !== "refresh" && kind !== "cancel";
    if (pending.current || !current(serial.current, authorizing) || (authorizing && (!history || live))) return;
    if (kind === "review" && (!target || ticket || !validDatabaseRoute(route))) return;
    const enrollment = (target?.engine === "oracle" && ticket?.needsOracleReader)
      || (target?.engine === "hbase" && ticket?.needsFlagsReader);
    if (kind === "bind" && (!api.bindReader || !enrollment
      || !token || expired || props.readOnly)) return;
    if (kind === "start" && (!ready || !target || !ticket)) return;
    if (kind === "cancel" && (!live || live.state === "cancelling" || props.readOnly)) return;
    const id = ++serial.current;
    const submitted = kind === "start" || kind === "bind" || kind === "cancel";
    pending.current = kind;
    editing.current = authorizing;
    setBusy(kind);
    setNotice(undefined);
    setReaderSaved(false);
    try {
      if (kind === "list") {
        const result = await api.list(binding);
        if (!current(id, true)) return;
        setCatalog(result.targets);
        setRoute(result.route);
        setFocus("picker");
        return;
      }
      if (kind === "review" && target) {
        const result = await api.prepare({ binding, owner, target, route });
        if (!current(id, true)) {
          void api.discard(result).catch(() => undefined);
          return;
        }
        reviewing.current = result;
        setTicket(result);
        setFocus("dismiss");
        return;
      }
      if (kind === "bind") {
        if (!ticket || !target || !token || !api.bindReader) throw new Error();
        reviewing.current = undefined;
        await api.bindReader({ binding, owner, target, route }, ticket, token);
        if (!current(id, true)) return;
        clear();
        setReaderSaved(true);
        setFocus("list");
        return;
      }
      let intended: string | undefined;
      if (kind === "start" && target && ticket) {
        reviewing.current = undefined;
        intended = await api.start({ binding, owner, target, route }, ticket, {
          exactAuthority, exactProjection, ...(names ? { approvedNames: [...names] } : {}),
        });
      } else if (kind === "cancel" && live) {
        intended = live.operationId;
        await (api.cancel ?? cancelDatabase)(binding, intended);
      }
      if (!current(id)) return;
      const records = await readHistory(binding);
      if (!current(id)) return;
      if (intended) {
        const row = records.find((r) => r.operationId === intended && r.dispatchId === binding.dispatchId);
        if (!row || (kind === "cancel" && (row.state === "ready" || row.state === "reading"))) throw new Error();
      }
      clear();
      setHistory(records);
      setFocus("refresh");
    } catch {
      if (!current(id)) return;
      clear();
      if (submitted || kind === "refresh") setHistory(undefined);
      setNotice(submitted ? "unknown" : kind === "refresh" ? "lost" : "changed");
      setFocus(submitted || kind === "refresh" ? "refresh" : "list");
    } finally {
      if (mounted.current && id === serial.current) {
        pending.current = undefined;
        setBusy(undefined);
      }
    }
  }

  return {
    history, catalog, target, route, ticket, busy, notice, focus, setFocus, live, ready,
    exactAuthority, checkAuthority, exactProjection, checkProjection, act, readerSaved,
    approved,
    approveMember(name: string, checked: boolean) {
      if (!names?.includes(name) || !ticket || ticket !== reviewing.current || expired || pending.current
        || !current(serial.current, true)) return;
      setApproved((old) => {
        const next = new Set(old);
        if (checked) next.add(name);
        else next.delete(name);
        return next;
      });
    },
    dismiss() { close(); },
    select(key: string) {
      if (!pending.current && !ticket && current(serial.current, true)) {
        setTarget(catalog.find((item) => item.targetRef === key));
      }
    },
    changeRoute(value: DatabaseRoute) {
      if (!pending.current && !ticket && current(serial.current, true)) setRoute(value);
    },
  };
}
