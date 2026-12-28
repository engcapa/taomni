import { useT } from "../../lib/i18n";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";

/** Only current, aggregated session evidence can be rendered here. */
export function FleetAcpBackground({ task }: { task: OrchestrationTask }) {
  const t = useT();
  const info = task.acpBackground;
  if (!info || !task.slotHeld || task.dispatchState !== "active" || !task.activeDispatchId
    || !/^acp-v2(?::.+)?$/i.test(task.agentId.trim())) return null;

  const { terminals, toolCalls, subagents, other } = info;
  const counts = [terminals, toolCalls, subagents, other];
  const reported = info.reported === true && counts.every((n) => Number.isSafeInteger(n) && n >= 0 && n <= 1024)
    && counts.some((n) => n > 0) && counts.reduce((sum, n) => sum + n, 0) <= 1024;
  return <div data-testid="fleet-acp-background" role="status"
    className="space-y-1 break-words rounded border border-[var(--taomni-card-border)] p-2 text-xs">
    <p>{reported ? t("orchestration.acpBackground", { terminals, toolCalls, subagents, other })
      : t("orchestration.acpBackgroundUnknown")}</p>
    <p className="text-[var(--taomni-text-muted)]">{t("orchestration.acpBackgroundStop")}</p>
  </div>;
}
