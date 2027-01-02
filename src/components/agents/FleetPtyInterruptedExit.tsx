import { useId, useLayoutEffect, useRef } from "react";
import { getLocale, useT } from "../../lib/i18n";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import type { PtyInterruptedExit } from "../../lib/orchestration/ptyInterruptedExit";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { exitView } from "../../stores/ptyExitOwner";
import { Button } from "../ui/Button";
import { useVaultStore } from "../../stores/vaultStore";

interface Props {
  task: OrchestrationTask;
  generation: string;
}

/** No input, reconnect, replay or completion action is valid after the fence. */
export function FleetPtyInterruptedExit({ task, generation }: Props) {
  const t = useT();
  const unlocked = useVaultStore((s) => s.state === "unlocked" && !s.requiresUnlock && !s.transitionPending);
  const view = fleet((state) => exitView(state, task, generation));
  const loading = fleet((state) => state.loading);
  const subscription = fleet((state) => state.subscriptionId);
  const description = useId();
  const button = useRef<HTMLButtonElement>(null);
  const restore = useRef(false);
  useLayoutEffect(() => {
    if (!loading && restore.current) {
      restore.current = false;
      if (document.activeElement === document.body && !document.hidden) button.current?.focus();
    }
  }, [loading]);

  if (!unlocked || !view) return null;
  function refresh() {
    const current = fleet.getState();
    if (current.loading || document.hidden || current.subscriptionId !== subscription
      || !view || exitView(current, task, generation) !== view) return;
    restore.current = document.activeElement === button.current;
    void current.refresh();
  }

  return <div className="min-w-0 space-y-1 break-words text-xs text-[var(--taomni-text)]">
    {view === "refresh"
      ? <p role="status" aria-atomic="true" data-testid="fleet-pty-interrupted-unavailable">
        {t(loading ? "orchestration.ptyInterruptedLoading" : "orchestration.ptyInterruptedMissing")}
      </p>
      : <Receipt receipt={view} />}
    <p id={description} data-testid="fleet-pty-interrupted-help" className="text-[var(--taomni-text-muted)]">
      {t("orchestration.ptyInterruptedRefreshHelp")}
    </p>
    <Button ref={button} busy={loading} onClick={refresh} aria-describedby={description}
      data-testid="fleet-pty-interrupted-refresh" className="max-w-full whitespace-normal px-2 py-1 text-xs">
      {t("orchestration.ptyInterruptedRefresh")}
    </Button>
  </div>;
}

function Receipt({ receipt }: { receipt: PtyInterruptedExit }) {
  const t = useT();
  const format = new Intl.DateTimeFormat(getLocale(), { dateStyle: "short", timeStyle: "medium" });
  const report = receipt.report === "accepted" ? "orchestration.ptyReviewAcceptedBeforeRestart"
    : receipt.report === "failed" ? "orchestration.ptyReviewFailedBeforeRestart"
      : "orchestration.ptyReviewMissingBeforeRestart";
  return (
    <section role="status" aria-atomic="true" data-testid="fleet-pty-interrupted-exit"
      className="min-w-0 space-y-1 break-words text-xs text-[var(--taomni-text)]">
      <p className="font-medium">{t("orchestration.ptyInterruptedTitle", { code: receipt.exitCode })}</p>
      <p>{t("orchestration.ptyInterruptedFigures", { lines: receipt.writtenCount, bytes: receipt.bytes })}</p>
      <p data-testid="fleet-pty-interrupted-report">{t(report)}</p>
      <p data-testid="fleet-pty-interrupted-timing" className="text-[var(--taomni-text-muted)]">
        {t("orchestration.ptyInterruptedTimes", {
          exited: format.format(receipt.observedAtMs), reopened: format.format(receipt.recoveredAtMs),
        })}
      </p>
      <p className="text-[var(--taomni-warning-text)]">{t("orchestration.ptyInterruptedBoundary")}</p>
    </section>
  );
}
