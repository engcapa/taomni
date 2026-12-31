import { useT } from "../../lib/i18n";
import type { UsageSummaryReport } from "../../lib/orchestration/ipc";

export function FleetMessagesCoverage({ report }: { report: UsageSummaryReport }) {
  const t = useT();
  const count = report.bySource.find((row) => row.source === "claude_jsonl")?.records;
  if (!count) return null;
  const data = report.messagesCoverage;
  if (!data) return <p>{t("orchestration.usageLegacyMessages")}</p>;
  const { standardTier, priorityTier, batchTier, tierConflicts,
    standardSpeed, fastSpeed, speedConflicts, thinkingReports, thinkingConflicts } = data;
  return <div data-testid="usage-messages-coverage" className="space-y-1 break-words">
    <p>{t("orchestration.usageTranscriptTier", {
      standard: standardTier, priority: priorityTier, batch: batchTier, conflicts: tierConflicts,
      unknown: count - standardTier - priorityTier - batchTier - tierConflicts,
    })}</p>
    <p>{t("orchestration.usageTranscriptSpeed", {
      standard: standardSpeed, fast: fastSpeed, conflicts: speedConflicts,
      unknown: count - standardSpeed - fastSpeed - speedConflicts,
    })}</p>
    <p>{t("orchestration.usageTranscriptThinking", {
      reported: thinkingReports, conflicts: thinkingConflicts, unknown: count - thinkingReports - thinkingConflicts,
    })}</p>
    {(thinkingReports !== count || tierConflicts > 0 || speedConflicts > 0)
      && <p>{t("orchestration.usageTranscriptIncomplete")}</p>}
  </div>;
}
