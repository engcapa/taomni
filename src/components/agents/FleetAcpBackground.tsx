import { useT } from "../../lib/i18n";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { FleetAcpControl } from "./FleetAcpControl";

/** Only the active, verified main window can inspect individual controls. */
export function FleetAcpBackground({ task }: { task: OrchestrationTask }) {
  const t = useT();
  const info = task.acpBackground;
  if (!info || !task.slotHeld || task.dispatchState !== "active" || !task.activeDispatchId
    || !/^acp-v2(?::.+)?$/i.test(task.agentId.trim())) return null;

  const { terminals, toolCalls, subagents, other } = info;
  const counts = [terminals, toolCalls, subagents, other];
  const reported = info.reported === true && counts.every((n) => Number.isSafeInteger(n) && n >= 0 && n <= 1024)
    && counts.some((n) => n > 0) && counts.reduce((sum, n) => sum + n, 0) <= 1024;
  const history = task.acpRecoveredHistory;
  const finished = history && [history.terminals, history.toolCalls, history.subagents];
  const total = finished?.reduce((sum, n) => sum + n, 0) ?? 0;
  const verified = reported && task.acpRecovery === "reconnected" && history && Object.keys(history).length === 5
    && history.reported === true && history.other === 0 && other === 0
    && finished?.every((n) => Number.isSafeInteger(n) && n >= 0)
    && total > 0 && total + terminals + toolCalls + subagents <= 32;
  const valid = history === undefined || verified;
  return <div data-testid="fleet-acp-background"
    className="space-y-1 break-words rounded border border-[var(--taomni-card-border)] p-2 text-xs">
    <p role="status">{reported ? t("orchestration.acpBackground", { terminals, toolCalls, subagents, other })
      : t("orchestration.acpBackgroundUnknown")}</p>
    {verified && history && <p data-testid="fleet-acp-background-history" role="status">
      {t("orchestration.acpRecoveredHistory", { terminals: history.terminals, toolCalls: history.toolCalls, subagents: history.subagents })}
    </p>}
    {!valid && <p role="alert">{t("orchestration.acpUnavailable")}</p>}
    {valid && reported && task.acpRecovery === "reconnected"
      && <p data-testid="fleet-acp-background-recovered" role="status">{t("orchestration.acpReconnectedBackground")}</p>}
    <p className="text-[var(--taomni-text-muted)]">{t("orchestration.acpBackgroundStop")}</p>
    {valid && reported && <FleetAcpControl task={task} />}
  </div>;
}
