import { useT } from "../../lib/i18n";
import { currentResidentAttempt, residentDelivery } from "../../lib/orchestration/acpResident";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";

interface Props {
  task: OrchestrationTask;
  generation: string;
}

/** Display delivery evidence only. This view cannot start or repeat a request. */
export function FleetAcpResident({ task, generation }: Props) {
  const t = useT();
  const data = residentDelivery(task, generation);
  if (!data) return null;
  const current = currentResidentAttempt(task);
  const codex = task.codexResident !== undefined;
  const claude = task.claudeResident !== undefined;
  const title = claude ? "orchestration.claudeResidentTitle"
    : codex ? "orchestration.codexResidentTitle"
    : current ? "orchestration.acpResidentTitle" : "orchestration.acpResidentHistoryTitle";
  const note = claude ? "orchestration.claudeResidentNote"
    : codex ? "orchestration.codexResidentNote" : "orchestration.acpResidentNote";
  return (
    <div className="min-w-0 space-y-1 break-words text-xs text-[var(--taomni-text)]"
      data-testid={claude ? "fleet-claude-resident" : codex ? "fleet-codex-resident" : "fleet-acp-resident"} role="status" aria-atomic="true">
      <p className="font-medium">{t(title)} · {t(current
        ? "orchestration.residentCurrentAttempt" : "orchestration.residentHistoryAttempt", { count: data.attempt })}</p>
      <p>{current ? t("orchestration.acpResidentStatus", {
        waiting: data.waiting, recorded: data.recorded, written: data.written,
      }) : t("orchestration.residentHistoryWrites", { written: data.written })}</p>
      {data.recovered > 0 && (
        <p data-testid={claude ? "fleet-claude-resident-recovered" : codex ? "fleet-codex-resident-recovered" : "fleet-acp-resident-recovered"}>
          {t("orchestration.acpResidentRecovery", { count: data.recovered })}
        </p>
      )}
      {data.uncertain > 0 && (
        <p data-testid={claude ? "fleet-claude-resident-unknown" : codex ? "fleet-codex-resident-unknown" : "fleet-acp-resident-unknown"}>
          {t("orchestration.acpResidentUncertain", { count: data.uncertain })}
        </p>
      )}
      {data.blocked > 0 && (
        <p data-testid={claude ? "fleet-claude-resident-blocked" : codex ? "fleet-codex-resident-blocked" : "fleet-acp-resident-blocked"}>
          {t("orchestration.acpResidentBlocked", { count: data.blocked })}
        </p>
      )}
      <p className="text-[var(--taomni-text-muted)]">{t(current ? note : "orchestration.residentHistoryNote")}</p>
    </div>
  );
}
