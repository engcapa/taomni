import { useLayoutEffect, useRef, useState } from "react";
import { getLocale, useT } from "../../lib/i18n";
import { PERIOD_LIMIT, type PeriodProgress } from "../../lib/orchestration/periodScan";
import { cancelComparison, comparisonStep, type Balance, type Detail } from "../../lib/orchestration/subscriptionBalance";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";

type State = { kind: "busy"; progress?: PeriodProgress }
  | { kind: "paused"; progress: PeriodProgress }
  | { kind: "compared"; detail: Detail }
  | { kind: "limit"; turns: number }
  | { kind: "failed" | "stopped" };

export function useSubscriptionComparison(generation: string, epoch: number, entry?: Balance) {
  const t = useT();
  const enabled = fleet((s) => s.capabilities.includes("billing.comparisonScan"));
  const [view, setView] = useState<State>();
  const pending = useRef(false);
  const serial = useRef(0);
  const outstanding = useRef<string | null>(null);
  const start = useRef<HTMLButtonElement>(null);
  const stop = useRef<HTMLButtonElement>(null);
  const progress = view && "progress" in view ? view.progress : undefined;
  const expired = useDeadline(progress?.expiresAtMs);
  const busy = view?.kind === "busy";
  const active = busy || view?.kind === "paused";

  function current(ticket: number) {
    const owner = fleet.getState();
    const user = vault.getState();
    return ticket === serial.current && owner.generation === generation && owner.windowLabel === "main"
      && owner.connected && owner.capabilities.includes("usage-ledger") && owner.capabilities.includes("billing.subscription")
      && owner.capabilities.includes("billing.comparisonScan") && user.securityEpoch === epoch
      && !user.requiresUnlock && !user.transitionPending && user.state !== "locked";
  }

  function discard() {
    serial.current++;
    pending.current = false;
    const ticket = outstanding.current;
    outstanding.current = null;
    if (ticket) void cancelComparison(generation, ticket).catch(() => {});
  }

  useLayoutEffect(() => {
    setView(undefined);
    return discard;
  }, [generation, epoch, entry, enabled]);

  useLayoutEffect(() => {
    if (expired && active) {
      discard();
      setView({ kind: "failed" });
      return;
    }
    if (!view) return;
    const target = active ? stop.current : start.current;
    if (target?.isConnected && target.ownerDocument.activeElement === target.ownerDocument.body) target.focus({ preventScroll: true });
  }, [active, expired, view]);

  async function compare(resume?: PeriodProgress) {
    if (!entry || !enabled || pending.current || !current(serial.current)) return;
    if (resume ? expired || view?.kind !== "paused" || outstanding.current !== resume.ticket : active) return;
    pending.current = true;
    const ticket = ++serial.current;
    let cursor = resume;
    setView({ kind: "busy", progress: resume });
    try {
      for (;;) {
        const result = await comparisonStep(generation, entry, cursor);
        if (!current(ticket)) {
          if (!cursor && result.status === "scanning") void cancelComparison(generation, result.progress.ticket).catch(() => {});
          return;
        }
        if (result.status !== "scanning") {
          outstanding.current = null;
          setView(result.status === "limit" ? { kind: "limit", turns: result.turns } : { kind: "compared", detail: result.detail });
          return;
        }
        outstanding.current = result.progress.ticket;
        if (!cursor && result.progress.turns > 256) {
          setView({ kind: "paused", progress: result.progress });
          return;
        }
        cursor = result.progress;
        setView({ kind: "busy", progress: cursor });
      }
    } catch {
      if (!current(ticket)) return;
      discard();
      setView({ kind: "failed" });
    } finally {
      if (current(ticket)) pending.current = false;
    }
  }

  function stopChecking() {
    discard();
    setView({ kind: "stopped" });
  }

  const controls = enabled && view ? <>
    {progress && active && <p role="progressbar" aria-label={t("orchestration.balanceCompare")} aria-live="polite"
      aria-valuenow={progress.checked} aria-valuemin={0} aria-valuemax={progress.turns} data-testid="usage-comparison-progress">
      {t("orchestration.comparisonProgress", { checked: progress.checked.toLocaleString(getLocale()),
        turns: progress.turns.toLocaleString(getLocale()), limit: PERIOD_LIMIT.toLocaleString(getLocale()) })}
    </p>}
    {active && <div className="flex flex-wrap gap-2" onKeyDown={(event) => {
      if (event.key !== "Escape" || event.repeat || event.nativeEvent.isComposing || event.keyCode === 229) return;
      event.preventDefault();
      event.stopPropagation();
      stopChecking();
    }}>
      <Button ref={stop} data-testid="usage-comparison-stop" onClick={stopChecking}>{t("orchestration.comparisonStop")}</Button>
      {view.kind === "paused" && <Button data-testid="usage-comparison-continue"
        onClick={() => void compare(view.progress)}>{t("orchestration.comparisonContinue")}</Button>}
    </div>}
    {view.kind === "limit" && <p role="alert" data-testid="usage-comparison-limit">
      {t("orchestration.comparisonLimit", { turns: view.turns.toLocaleString(getLocale()), limit: PERIOD_LIMIT.toLocaleString(getLocale()) })}
    </p>}
    {view.kind === "failed" && <p role="alert" data-testid="usage-comparison-error">{t("orchestration.comparisonFailed")}</p>}
    {view.kind === "stopped" && <p role="status" data-testid="usage-comparison-stopped">{t("orchestration.comparisonStopped")}</p>}
  </> : null;

  return { start, enabled, compare, controls, busy, active, detail: view?.kind === "compared" ? view.detail : undefined };
}
