import { useEffect, useEffectEvent, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { getLocale, useT } from "../../lib/i18n";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import {
  sqliteReceipt, sqliteTickets, type SqliteReceipt, type SqliteTicket,
} from "../../lib/orchestration/sqliteReceipt";
import { useOrchestrationStore as useFleet } from "../../stores/orchestrationStore";
import { useVaultStore as useVault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

const pageSize = 10;
const date = (ms: number) => new Date(ms).toLocaleString(getLocale());
const states = {
  pending: "orchestration.sqlitePending",
  inactive: "orchestration.sqliteInactive",
  consumed: "orchestration.sqliteConsumed",
  expired: "orchestration.sqliteExpired",
  withdrawn: "orchestration.sqliteWithdrawn",
} as const satisfies Record<SqliteReceipt["state"], string>;

// Keep the selected ID and immutable subject on ordinary resubscriptions.
// All operation state, including any confirm dialog, remains scoped to the
// original subscription, snapshot, assignment and Vault epoch.
const selection = (row: SqliteTicket) => JSON.stringify([
  row.generation, row.runId, row.taskId, row.dispatchId, row.approvalId,
  row.previewHash, row.createdAtMs, row.expiresAtMs, row.targetId, row.branch,
]);
const binding = (row: SqliteTicket, task: OrchestrationTask, epoch: number, active: boolean) => JSON.stringify([
  row, epoch, active, task.agentId, task.branch, task.state, task.revision,
  task.activeDispatchId, task.dispatchState, task.requestedScope,
]);

function stillCurrent(row: SqliteTicket, bound: string) {
  const current = useFleet.getState();
  const security = useVault.getState();
  if (security.state === "locked" || security.requiresUnlock || security.transitionPending
    || current.loading || !current.connected || current.windowLabel !== "main"
    || current.selectedTaskId !== row.taskId || current.page !== "feed"
    || !current.capabilities.includes("sqlite.ownerReceipt")
    || current.generation !== row.generation || current.subscriptionId !== row.subscriptionId) return false;
  const task = current.tasks.find((it) => it.id === row.taskId && it.runId === row.runId);
  const run = current.runs.find((it) => it.id === row.runId);
  if (!task || task.planOnly || !run || (run.state !== "active" && run.state !== "settled")) return false;
  return sqliteTickets(current.approvals, row.generation, row.subscriptionId, row.runId, row.taskId)
    .some((item) => binding(item, task, security.securityEpoch, run.state === "active") === bound);
}

type Stage = "reading" | "confirming" | "sending";
type Notice = "cancelled" | "failed" | "late";
type Review = {
  ticket: SqliteTicket;
  bound: string;
  canWithdraw: boolean;
};

function ReceiptReview({ ticket, bound, canWithdraw }: Review) {
  const t = useT();
  const [stage, setStage] = useState<Stage | null>("reading");
  const [notice, setNotice] = useState<Notice>();
  const [receipt, setReceipt] = useState<SqliteReceipt>();
  const operation = useRef(0);
  const active = useRef(false);
  const dialog = useRef<AbortController | undefined>(undefined);
  const focusAfter = useRef<"refresh" | "revoke" | null>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const revoke = useRef<HTMLButtonElement>(null);
  const live = (id: number) => id === operation.current && !document.hidden && stillCurrent(ticket, bound);

  function invalidate() {
    operation.current++;
    active.current = false;
    dialog.current?.abort();
    setStage(null);
    setReceipt(undefined);
    setNotice("late");
  }

  async function inspect() {
    if (active.current || !live(operation.current)) return;
    const id = ++operation.current;
    active.current = true;
    setStage("reading");
    setNotice(undefined);
    setReceipt(undefined);
    try {
      const result = await sqliteReceipt(ticket);
      if (!live(id)) return;
      if (result.state === "pending" && !canWithdraw) throw new Error();
      setReceipt(result);
    } catch {
      if (live(id)) setNotice("failed");
    } finally {
      if (id === operation.current) {
        active.current = false;
        setStage(null);
      }
    }
  }

  const checkSelection = useEffectEvent(inspect);
  useLayoutEffect(() => {
    let mounted = true;
    const hide = () => {
      if (document.hidden) invalidate();
    };
    const verify = () => {
      if (!stillCurrent(ticket, bound)) invalidate();
    };
    document.addEventListener("visibilitychange", hide);
    const offFleet = useFleet.subscribe(verify);
    const offVault = useVault.subscribe(verify);
    // A fresh subscription can only request readback of this same ticket.
    queueMicrotask(() => { if (mounted) void checkSelection(); });
    return () => {
      mounted = false;
      operation.current++;
      active.current = false;
      offVault();
      offFleet();
      document.removeEventListener("visibilitychange", hide);
      dialog.current?.abort();
    };
  }, [bound, ticket]);

  useEffect(() => {
    if (receipt?.state !== "pending") return;
    const timer = window.setTimeout(invalidate, Math.max(1, ticket.expiresAtMs - Date.now()));
    return () => window.clearTimeout(timer);
  }, [receipt, ticket.expiresAtMs]);

  useLayoutEffect(() => {
    if (stage || !focusAfter.current) return;
    const control = focusAfter.current === "revoke" ? revoke.current : refresh.current;
    focusAfter.current = null;
    // Restore focus with the receipt, before paint. A slow native reply
    // must not pull the owner back from a different control.
    const focused = document.activeElement;
    if (!document.hidden && (!focused || focused === document.body
      || focused === revoke.current || focused === refresh.current)) {
      (control ?? refresh.current)?.focus();
    }
  }, [stage]);

  async function withdraw() {
    if (!canWithdraw || active.current || receipt?.state !== "pending" || !receipt.review
      || !live(operation.current)) return;
    if (ticket.expiresAtMs <= Date.now()) return invalidate();
    active.current = true;
    const id = ++operation.current;
    const controller = new AbortController();
    dialog.current = controller;
    focusAfter.current = "revoke";
    setStage("confirming");
    setNotice(undefined);
    try {
      const ok = await confirmAppDialog({
        title: t("orchestration.sqliteWithdrawTitle"),
        message: t("orchestration.sqliteConsent", {
          target: ticket.targetId, branch: ticket.branch, run: ticket.runId, task: ticket.taskId,
          dispatch: ticket.dispatchId, approval: ticket.approvalId, hash: ticket.previewHash,
          expires: date(ticket.expiresAtMs),
        }),
        confirmLabel: t("orchestration.sqliteWithdraw"),
        danger: true,
        signal: controller.signal,
      });
      if (!live(id) || controller.signal.aborted) return;
      if (ticket.expiresAtMs <= Date.now()) return invalidate();
      if (!ok) {
        setNotice("cancelled");
        return;
      }
      setStage("sending");
      setReceipt(undefined);
      const closed = await sqliteReceipt(ticket, receipt.review);
      if (live(id)) setReceipt(closed);
    } catch {
      if (live(id)) {
        setReceipt(undefined);
        setNotice("failed");
      }
    } finally {
      if (dialog.current === controller) dialog.current = undefined;
      if (id === operation.current) {
        active.current = false;
        setStage(null);
      }
    }
  }

  return <>
    <div className="break-all" data-testid="fleet-sqlite-target">
      <p><bdi>{ticket.targetId}</bdi> · <bdi>{ticket.branch}</bdi></p>
      <p>{t("orchestration.sqliteIdentity", { run: ticket.runId, task: ticket.taskId, dispatch: ticket.dispatchId })}</p>
      <p>{ticket.approvalId} · {t("orchestration.expires")} {date(ticket.expiresAtMs)}</p>
      <p>{t("orchestration.sqliteDigest", { hash: ticket.previewHash })}</p>
    </div>
    {stage && <p role="status" data-testid="fleet-sqlite-working">
      {t(stage === "reading" ? "orchestration.sqliteReading"
        : stage === "sending" ? "orchestration.sqliteSending" : "orchestration.sqliteConfirming")}
    </p>}
    {receipt && <div role="status" className="space-y-1" data-testid="fleet-sqlite-receipt">
      <p>{t(states[receipt.state])}</p>
      <p className="text-[var(--taomni-text-muted)]">{t(receipt.state === "consumed" || receipt.state === "withdrawn"
        ? "orchestration.sqliteRecordedAt" : "orchestration.sqliteApprovedAt", { at: date(receipt.recordedAtMs) })}</p>
    </div>}
    {notice && <p role={notice === "cancelled" ? "status" : "alert"} data-testid="fleet-sqlite-notice">
      {t(notice === "late" ? "orchestration.sqliteStale"
        : notice === "failed" ? "orchestration.sqliteUnknown" : "orchestration.sqliteCancelled")}
    </p>}
    <div className="flex flex-wrap gap-2">
      <Button ref={refresh} data-testid="fleet-sqlite-refresh" disabled={!!stage} busy={stage === "reading"}
        onClick={() => { focusAfter.current = "refresh"; void inspect(); }}>
        {t("orchestration.sqliteRefresh")}
      </Button>
      {receipt?.state === "pending" && canWithdraw &&
        <Button ref={revoke} variant="danger" data-testid="fleet-sqlite-withdraw"
          disabled={!!stage} onClick={() => void withdraw()}>{t("orchestration.sqliteWithdraw")}</Button>}
    </div>
  </>;
}

export function FleetSqliteReceipts({ task, active }: { task: OrchestrationTask; active: boolean }) {
  const t = useT();
  const generation = useFleet((s) => s.generation);
  const subscription = useFleet((s) => s.subscriptionId);
  const offered = useFleet((s) => s.capabilities.includes("sqlite.ownerReceipt"));
  const approvals = useFleet((s) => s.approvals);
  const loading = useFleet((s) => s.loading);
  const epoch = useVault((s) => s.securityEpoch);
  const [picked, setPicked] = useState("");
  const [offset, setOffset] = useState(0);
  const picker = useRef<HTMLSelectElement>(null);
  const hint = useId();
  const rows = useMemo(() => offered && subscription
    ? sqliteTickets(approvals, generation, subscription, task.runId, task.id) : [],
  [offered, subscription, generation, approvals, task.id, task.runId]);
  const index = picked ? rows.findIndex((row) => selection(row) === picked) : -1;
  const ticket = index >= 0 ? rows[index] : undefined;
  const start = Math.floor((ticket ? index : Math.min(offset, rows.length - 1)) / pageSize) * pageSize;
  const items = rows.slice(start, start + pageSize);
  const bound = ticket ? binding(ticket, task, epoch, active) : "";
  function page(next: number) {
    setPicked("");
    setOffset(next);
    picker.current?.focus();
  }
  if (!rows.length) return null;
  return <section data-testid="fleet-sqlite-approvals"
    className="min-w-0 space-y-2 rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)] p-3.5 text-xs">
    <h3 className="font-medium">{t("orchestration.sqliteTitle")}</h3>
    <p id={hint}>{t("orchestration.sqliteHint")}</p>
    {rows.length > pageSize && <div className="flex flex-wrap items-center gap-2">
      <Button data-testid="fleet-sqlite-prev" disabled={loading || !start}
        onClick={() => page(start - pageSize)}>{t("orchestration.sqlitePrevious")}</Button>
      <span role="status" data-testid="fleet-sqlite-position">
        {t("orchestration.sqlitePosition", { start: start + 1, end: start + items.length, count: rows.length })}
      </span>
      <Button data-testid="fleet-sqlite-next" disabled={loading || start + items.length >= rows.length}
        onClick={() => page(start + pageSize)}>{t("orchestration.sqliteNext")}</Button>
    </div>}
    <label className="block space-y-1">
      <span>{t("orchestration.sqliteChoice")}</span>
      <select ref={picker} className="taomni-input w-full" aria-describedby={hint} disabled={loading}
        data-testid="fleet-sqlite-choice" value={ticket?.approvalId ?? ""}
        onChange={(event) => {
          const row = items.find((item) => item.approvalId === event.target.value);
          setOffset(start);
          setPicked(row ? selection(row) : "");
        }}>
        <option value="">{t("orchestration.sqlitePrompt")}</option>
        {items.map((item) => <option key={item.approvalId} value={item.approvalId}>
          {item.targetId} · {item.approvalId}
        </option>)}
      </select>
    </label>
    {ticket && !loading && <ReceiptReview key={bound} ticket={ticket} bound={bound}
      canWithdraw={!!(active && task.dispatchState === "active" && ticket.dispatchId === task.activeDispatchId
        && task.branch === ticket.branch && task.requestedScope?.includes("db.describe_table")
        && task.requestedScope.includes("worktree:read"))} />}
  </section>;
}
