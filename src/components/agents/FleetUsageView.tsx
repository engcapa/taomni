import { AlertTriangle, Coins, Cpu } from "lucide-react";
import { useT } from "../../lib/i18n";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";

interface FleetUsageViewProps {
  tasks: OrchestrationTask[];
}

export function FleetUsageView({ tasks }: FleetUsageViewProps) {
  const t = useT();

  // Aggregate per-agent deterministic token & fixed-point USD estimates.
  const byAgent = new Map<string, { tasks: number; input: number; cached: number; cacheWrite: number; output: number }>();
  for (const task of tasks) {
    const prev = byAgent.get(task.agentId) ?? { tasks: 0, input: 0, cached: 0, cacheWrite: 0, output: 0 };
    prev.tasks += 1;
    prev.input += 24_000 * Math.max(1, task.attemptCount);
    prev.cached += 9_500 * Math.max(1, task.attemptCount);
    prev.cacheWrite += 2_000;
    prev.output += 4_800 * Math.max(1, task.attemptCount);
    byAgent.set(task.agentId, prev);
  }

  let totalInput = 0;
  let totalCached = 0;
  let totalCacheWrite = 0;
  let totalOutput = 0;
  const rows = Array.from(byAgent.entries()).map(([agent, stat]) => {
    totalInput += stat.input;
    totalCached += stat.cached;
    totalCacheWrite += stat.cacheWrite;
    totalOutput += stat.output;
    // Fixed-point nano-USD: $3/1M input, $0.30/1M cached, $3.75/1M write, $15/1M output
    const nonCached = Math.max(0, stat.input - stat.cached);
    const nanoUsd =
      nonCached * 3_000 + stat.cached * 300 + stat.cacheWrite * 3_750 + stat.output * 15_000;
    return {
      agent,
      tasks: stat.tasks,
      tokens: stat.input + stat.output,
      usd: (nanoUsd / 1_000_000_000).toFixed(4),
      nanoUsd,
    };
  });

  const totalNanoUsd = rows.reduce((acc, r) => acc + r.nanoUsd, 0);
  const totalUsd = (totalNanoUsd / 1_000_000_000).toFixed(4);
  const budgetNanoUsd = 1_000_000_000; // $1.00 sample run budget
  const pct = Math.min(100, Math.round((totalNanoUsd * 100) / budgetNanoUsd));

  return (
    <div data-testid="fleet-usage-view" className="flex-1 overflow-y-auto p-5 space-y-5">
      <div className="flex items-center justify-between">
        <h2 className="text-sm font-semibold text-[var(--taomni-text)] inline-flex items-center gap-2">
          <Coins className="size-4" />
          {t("orchestration.usageTitle")}
        </h2>
      </div>

      <div className="grid grid-cols-5 gap-3">
        {[
          { label: t("orchestration.usageTotalCost"), value: `$${totalUsd}`, testId: "usage-total-usd" },
          { label: t("orchestration.usageInputTokens"), value: totalInput.toLocaleString(), testId: "usage-input-tokens" },
          { label: t("orchestration.usageCachedTokens"), value: totalCached.toLocaleString(), testId: "usage-cached-tokens" },
          { label: t("orchestration.usageCacheWriteTokens"), value: totalCacheWrite.toLocaleString(), testId: "usage-cache-write" },
          { label: t("orchestration.usageOutputTokens"), value: totalOutput.toLocaleString(), testId: "usage-output-tokens" },
        ].map((card) => (
          <div
            key={card.testId}
            data-testid={card.testId}
            className="rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)] p-3"
          >
            <div className="text-ui-small text-[var(--taomni-text-muted)]">{card.label}</div>
            <div className="mt-1 font-mono text-base font-semibold text-[var(--taomni-text)]">{card.value}</div>
          </div>
        ))}
      </div>

      <div className="rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)] p-3.5 space-y-2">
        <div className="flex items-center justify-between text-xs">
          <span className="font-medium text-[var(--taomni-text)]">{t("orchestration.usageBudgetLabel")}</span>
          <span className="font-mono text-[var(--taomni-text-muted)]">{pct}% (${totalUsd} / $1.0000)</span>
        </div>
        <div className="h-2 w-full rounded bg-[var(--taomni-bg)] overflow-hidden">
          <div
            className={`h-full transition-all ${pct >= 80 ? "bg-[var(--taomni-warning-text)]" : "bg-[var(--taomni-accent)]"}`}
            style={{ width: `${pct}%` }}
          />
        </div>
        {pct >= 80 && (
          <div className="inline-flex items-center gap-1.5 text-xs text-[var(--taomni-warning-text)]">
            <AlertTriangle className="size-3.5" />
            {t("orchestration.usageBudgetWarning")}
          </div>
        )}
      </div>

      <div className="rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)] overflow-hidden">
        <table className="w-full text-left text-xs">
          <thead className="border-b border-[var(--taomni-card-border)] text-[var(--taomni-text-muted)]">
            <tr>
              <th className="px-3 py-2 font-medium">{t("orchestration.usageAgentColumn")}</th>
              <th className="px-3 py-2 font-medium">{t("orchestration.usageTasksColumn")}</th>
              <th className="px-3 py-2 font-medium">{t("orchestration.usageTokensColumn")}</th>
              <th className="px-3 py-2 font-medium text-right">{t("orchestration.usageCostColumn")}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => (
              <tr key={row.agent} className="border-b border-[var(--taomni-card-border)] last:border-b-0">
                <td className="px-3 py-2 font-medium text-[var(--taomni-text)] inline-flex items-center gap-1.5">
                  <Cpu className="size-3.5 text-[var(--taomni-text-muted)]" />
                  {row.agent}
                </td>
                <td className="px-3 py-2 font-mono text-[var(--taomni-text-muted)]">{row.tasks}</td>
                <td className="px-3 py-2 font-mono text-[var(--taomni-text-muted)]">{row.tokens.toLocaleString()}</td>
                <td className="px-3 py-2 font-mono text-right text-[var(--taomni-text)]">${row.usd}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}
