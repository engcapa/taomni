import { useLayoutEffect, useRef, useState } from "react";
import { getLocale, useT } from "../../lib/i18n";
import { PERIOD_LIMIT, type PeriodProgress } from "../../lib/orchestration/periodScan";
import {
  cancelWindows, compareWindows, type BillingWindow, type WindowComparison, type WindowRequest,
} from "../../lib/orchestration/periodWindows";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";
import { usd as decimal, type Budget } from "./budgetPeriod";

const differences = {
  equal: "orchestration.windowsEqual",
  reportHigher: "orchestration.windowsReportHigher",
  scopeHigher: "orchestration.windowsScopeHigher",
} as const;

function Detail({ row, reset }: { row: BillingWindow; reset: number }) {
  const t = useT();
  const money = (value: string) => row.currency + " " + decimal(value);
  return <li className="space-y-1 border-t border-[var(--taomni-card-border)] py-2">
    <p className="font-medium">{t("orchestration.periodSourcesIdentity", {
      provider: row.provider, issuer: row.issuerAlias, account: row.accountAlias,
    })}</p>
    <p>{t("orchestration.windowsDates", {
      plan: row.planId, version: row.revision, start: new Date(row.startMs).toISOString(), end: new Date(row.endMs).toISOString(),
    })}</p>
    <p>{t(row.endMs === reset ? "orchestration.windowsAligned" : row.endMs < reset
      ? "orchestration.windowsEarlier" : "orchestration.windowsLater")}</p>
    <p>{t("orchestration.windowsCounts", {
      turns: row.turns, held: row.held, unmatched: row.unmatched, after: row.afterReset,
    })}</p>
    <p>{t("orchestration.windowsNet", {
      gross: money(row.grossNano), discount: money(row.discountNano), net: money(row.netNano),
    })}</p>
    <p>{t("orchestration.windowsSigned", {
      time: new Date(row.observedAtMs).toISOString(), used: money(row.usedNano), left: money(row.remainingNano),
    })}</p>
    <p>{t("orchestration.windowsCovered", {
      prior: money(row.throughReportNano), later: money(row.afterReportNano), count: row.newer,
    })}</p>
    <p>{t(differences[row.comparison], { difference: money(row.differenceNano) })}</p>
  </li>;
}

type Props = { generation: string; epoch: number; budget: Budget; target: WindowRequest };
type State = { phase: "busy" | "paused"; progress?: PeriodProgress }
  | { phase: "ready"; comparison: WindowComparison; progress: PeriodProgress }
  | { phase: "limit" | "absent"; turns: number }
  | { phase: "failed" | "stopped" };

function permitted(owner: ReturnType<typeof fleet.getState>, generation: string, trigger: boolean) {
  return owner.connected && owner.windowLabel === "main" && owner.generation === generation
    && (!trigger || owner.capabilities.includes("billing.triggerBoundary"))
    && ["billing.boundary", "billing.sharedBoundary", "billing.turnBoundary", "billing.periodWindows"]
      .every((p) => owner.capabilities.includes(p));
}

// Read-only inspection has an independent ticket. No date, selected
// approval, amount or policy is returned to the renewal form.
export function FleetPeriodWindows(props: Props) {
  const allowed = fleet((s) => permitted(s, props.generation, "trigger" in props.target));
  const open = vault((s) => s.securityEpoch === props.epoch && s.state !== "locked" && !s.requiresUnlock && !s.transitionPending);
  return allowed && open ? <Inspector {...props} /> : null;
}

function Inspector({ generation, epoch, target, budget }: Props) {
  const t = useT();
  const [state, setState] = useState<State>();
  const version = useRef(0);
  const pending = useRef(false);
  const ticket = useRef<string | null>(null);
  const read = useRef<HTMLButtonElement>(null);
  const dismiss = useRef<HTMLButtonElement>(null);
  const progress = state && "progress" in state ? state.progress : undefined;
  const expired = useDeadline(progress?.expiresAtMs);
  const busy = !expired && (state?.phase === "busy" || state?.phase === "paused");
  const details = !expired && state?.phase === "ready" ? state.comparison : undefined;

  function release() {
    const id = ticket.current;
    ticket.current = null;
    if (id) void cancelWindows(generation, id).catch(() => {});
  }

  useLayoutEffect(() => {
    setState(undefined);
    return () => {
      version.current++;
      pending.current = false;
      release();
    };
  }, [budget, generation]);

  useLayoutEffect(() => {
    if (!state) return;
    const node = busy ? dismiss.current : read.current;
    if (node?.isConnected && node.ownerDocument.activeElement === node.ownerDocument.body) node.focus({ preventScroll: true });
  }, [busy, state]);

  function close() {
    version.current++;
    pending.current = false;
    release();
    setState(busy ? { phase: "stopped" } : undefined);
    if (!busy) read.current?.focus({ preventScroll: true });
  }

  async function inspect(resume?: PeriodProgress) {
    if (pending.current && !expired) return;
    if (resume && (state?.phase !== "paused" || expired || resume.ticket !== ticket.current)) return;
    if (!resume) release();
    const key = ++version.current;
    const current = () => {
      const security = vault.getState();
      return key === version.current && security.securityEpoch === epoch && !security.requiresUnlock
        && !security.transitionPending && security.state !== "locked"
        && permitted(fleet.getState(), generation, "trigger" in target);
    };
    if (!current()) return;
    pending.current = true;
    let position = resume;
    setState({ phase: "busy", progress: resume });
    try {
      for (;;) {
        const reply = await compareWindows(generation, target, position);
        if (!current()) {
          if (!position && reply.status === "scanning") void cancelWindows(generation, reply.progress.ticket).catch(() => {});
          return;
        }
        if (reply.status !== "scanning") {
          ticket.current = null;
          setState(reply.status === "compared" ? { phase: "ready", progress: reply.progress, comparison: reply.comparison }
            : { phase: reply.status, turns: reply.turns });
          return;
        }
        ticket.current = reply.progress.ticket;
        if (!position && reply.progress.turns > 128) {
          setState({ phase: "paused", progress: reply.progress });
          return;
        }
        position = reply.progress;
        setState({ phase: "busy", progress: position });
      }
    } catch {
      if (current()) {
        release();
        setState({ phase: "failed" });
      }
    } finally {
      if (version.current === key) pending.current = false;
    }
  }

  return <div className="space-y-2 break-words" onKeyDown={(event) => {
    if ((!busy && !details) || event.key !== "Escape" || event.repeat || event.nativeEvent.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    event.stopPropagation();
    close();
  }}>
    <p className="text-[var(--taomni-text-muted)]">{t("orchestration.windowsHint")}</p>
    <div className="flex flex-wrap gap-2">
      <Button ref={read} data-testid="fleet-windows-read" onClick={() => void inspect()} disabled={busy}
        busy={busy && state?.phase === "busy"}>{t("orchestration.windowsRead")}</Button>
      {(busy || details) && <Button ref={dismiss} data-testid="fleet-windows-dismiss" onClick={close}>
        {t(busy ? "orchestration.periodScanStop" : "orchestration.windowsClose")}
      </Button>}
      {!expired && state?.phase === "paused" && <Button data-testid="fleet-windows-start" onClick={() => void inspect(state.progress)}>
        {t("orchestration.periodScanStart")}
      </Button>}
    </div>
    {busy && progress && <p role="progressbar" aria-live="polite" data-testid="fleet-windows-progress"
      aria-label={t("orchestration.windowsRead")} aria-valuenow={progress.checked} aria-valuemin={0} aria-valuemax={progress.turns}>
      {t("orchestration.periodScanProgress", {
        checked: progress.checked.toLocaleString(getLocale()), turns: progress.turns.toLocaleString(getLocale()),
        limit: PERIOD_LIMIT.toLocaleString(getLocale()),
      })}
    </p>}
    {(expired || state?.phase === "failed") && <p role="alert" data-testid="fleet-windows-error">{t("orchestration.windowsError")}</p>}
    {state?.phase === "stopped" && <p role="status" data-testid="fleet-windows-stopped">{t("orchestration.windowsStopped")}</p>}
    {state?.phase === "absent" && <p role="status" data-testid="fleet-windows-absent">{t("orchestration.windowsAbsent")}</p>}
    {state?.phase === "limit" && <p role="status" data-testid="fleet-windows-limit">
      {t("orchestration.windowsLimit", { turns: state.turns, limit: PERIOD_LIMIT })}
    </p>}
    {details && progress && <div data-testid="fleet-windows-result" className="space-y-2 tabular-nums">
      <p role="status">{t("orchestration.windowsSummary", {
        time: new Date(target.resetAtMs).toISOString(), count: details.windows.length, accounts: details.accounts, turns: progress.turns,
      })}</p>
      {"trigger" in target && details.occurrences !== null && <p>
        {t(target.trigger.kind === "cron" ? "orchestration.periodCronCoverage" : "orchestration.periodWebhookCoverage", {
          id: target.trigger.id, occurrences: details.occurrences, turns: progress.turns,
        })}
      </p>}
      <p className="text-[var(--taomni-text-muted)]">{t("orchestration.windowsDifference")}</p>
      <ol tabIndex={0} aria-label={t("orchestration.windowsRead")} className="max-h-72 space-y-1 overflow-y-auto">
        {details.windows.map((row) => <Detail key={JSON.stringify([row.accountAlias, row.planId, row.startMs])}
          row={row} reset={target.resetAtMs} />)}
      </ol>
    </div>}
  </div>;
}
