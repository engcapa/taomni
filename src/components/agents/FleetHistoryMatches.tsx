import { createContext, useCallback, useContext, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useT } from "../../lib/i18n";
import type { HistoryHits } from "../../lib/orchestration/historySearch";
import { useOrchestrationStore as fleet, type OrchestrationUiState } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { useObservedOwner } from "./useObservedOwner";

export type HistoryWindow = { busy: boolean; pending: { current: boolean }; onClose(): void };
type Verification = { verify(): Promise<void>; changed(): void };
type Visit = Verification & { key: string; id: string; current(): boolean };
type Navigation = { blocked: boolean; checking?: string; open(visit: Visit): void };
const NavigationContext = createContext<Navigation | null>(null);

// The original opener is removed when the task changes. Focus its counterpart
// in the new detail only if focus wasn't already moved by the user or a dialog.
function focusTools(id: string) {
  const { generation, subscriptionId } = fleet.getState();
  const epoch = vault.getState().securityEpoch;
  window.requestAnimationFrame(() => {
    const s = fleet.getState();
    const security = vault.getState();
    if (s.selectedTaskId !== id || s.generation !== generation || s.subscriptionId !== subscriptionId
      || s.page !== "feed" || !s.connected || s.windowLabel !== "main" || security.securityEpoch !== epoch
      || security.state === "locked" || security.requiresUnlock || security.transitionPending || document.hidden
      || document.activeElement !== document.body || document.querySelector('[role="dialog"]')) return;
    document.querySelector<HTMLButtonElement>('[data-testid="fleet-task-detail"] [data-testid="fleet-run-tools"]')?.focus();
  });
}

// A single outstanding click across all three modes. It can only select a
// task from the existing feed after the original result has been rechecked.
export function HistoryNavigation({ busy, pending, onClose, signal, children }:
  HistoryWindow & { signal: AbortSignal; children: ReactNode }) {
  const flight = useRef<Visit | null>(null);
  const [checking, setChecking] = useState<string>();
  useLayoutEffect(() => {
    if (busy) {
      flight.current = null;
      setChecking(undefined);
    }
    return () => { flight.current = null; };
  }, [busy]);

  async function open(visit: Visit) {
    const usable = () => !signal.aborted && !busy && !pending.current && !document.hidden && visit.current();
    if (flight.current || !usable()) return;
    flight.current = visit;
    setChecking(visit.key);
    function finish() {
      if (flight.current !== visit) return false;
      flight.current = null;
      setChecking(undefined);
      return usable();
    }
    const timer = setTimeout(() => { if (finish()) visit.changed(); }, 4000);
    try {
      await visit.verify();
      if (!finish()) return;
      onClose();
      fleet.getState().selectTask(visit.id);
      focusTools(visit.id);
    } catch {
      if (finish()) visit.changed();
    } finally {
      clearTimeout(timer);
    }
  }

  return <NavigationContext.Provider value={{ blocked: busy || !!checking, checking, open }}>
    {children}
  </NavigationContext.Provider>;
}

type Props = Verification & {
  runId: string;
  hits: HistoryHits;
  mode: "index" | "compare" | "sources";
  member: number;
};

function TaskLink({ id, position, hits, runId, mode, member, verify, changed }: Props & { id: string; position: number }) {
  const t = useT();
  const navigation = useContext(NavigationContext);
  const resolve = useCallback((state: OrchestrationUiState, target: string) => {
    const rows = state.tasks.filter((row) => row.id === target);
    const row = rows[0];
    if (state.loading || rows.length !== 1 || row.runId !== runId) return null;
    return JSON.stringify([row.runId, row.createdAtMs, row.revision, row.attemptCount, row.activeDispatchId, row.state]);
  }, [runId]);
  const task = useObservedOwner(id, resolve);
  const visible = useRef<HistoryHits | null>(null);
  useLayoutEffect(() => {
    visible.current = hits;
    return () => { visible.current = null; };
  }, [hits]);
  // A transient replacement invalidates this link until a fresh search.
  if (!navigation || !task.binding || task.revision !== 0) return null;
  const key = `${mode}-${member}-${position}`;
  return <Button variant="ghost" data-testid={`fleet-history-task-${mode}-${member}-${position}`} busy={navigation.checking === key}
    disabled={navigation.blocked} aria-label={t("orchestration.indexOpenTaskLabel", { id })}
    onClick={() => navigation.open({ id, key, verify, changed, current: () => visible.current === hits && task.current() })}>
    {t("orchestration.indexOpenTask")}
  </Button>;
}

export function FleetHistoryMatches(props: Props) {
  const t = useT();
  const { hits } = props;
  const tasks = hits.source === "tasks" && !!hits.entities.length;
  return <>
    {tasks && <p className="text-[var(--taomni-text-muted)]">{t("orchestration.indexOpenTaskHint")}</p>}
    <ul className="taomni-mono break-all">
      {hits.entities.map((id, index) => <li key={id} className="flex flex-wrap items-center gap-x-2">
        <span>{id}</span>
        {tasks && <TaskLink {...props} id={id} position={index + 1} />}
      </li>)}
    </ul>
  </>;
}
