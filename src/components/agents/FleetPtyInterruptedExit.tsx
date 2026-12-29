import { getLocale, useT } from "../../lib/i18n";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { interruptedExit } from "../../lib/orchestration/ptyInterruptedExit";
import { useVaultStore } from "../../stores/vaultStore";

interface Props {
  task: OrchestrationTask;
  generation: string;
}

/** No input, reconnect, replay or completion action is valid after the fence. */
export function FleetPtyInterruptedExit({ task, generation }: Props) {
  const t = useT();
  const unlocked = useVaultStore((s) => s.state === "unlocked" && !s.requiresUnlock && !s.transitionPending);
  const receipt = unlocked && interruptedExit(task, generation);
  if (!receipt) return null;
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
