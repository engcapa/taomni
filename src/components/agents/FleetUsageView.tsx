import { observedWeek, usageTokens } from "./usageTokens";
import { Coins, Cpu } from "lucide-react";
import { useT } from "../../lib/i18n";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";

interface FleetUsageViewProps {
  tasks: OrchestrationTask[];
}

export function FleetUsageView({ tasks }: FleetUsageViewProps) {
  const t = useT();

  const byAgent = new Map<string, { tasks: number; tokens: number; cost: bigint; unknown: boolean; metered: boolean }>();
  let totalInput = 0;
  let totalCached = 0;
  let totalCacheWrite = 0;
  let totalOutput = 0;
  let totalCost = 0n;
  const week = observedWeek(tasks);
  const peak = Math.max(1, ...week.map((day) => day.count ?? 0));
  let hasUsage = false;
  let hasPrice = false;
  for (const task of tasks) {
    const stat = byAgent.get(task.agentId) ?? { tasks: 0, tokens: 0, cost: 0n, unknown: false, metered: false };
    stat.tasks += 1;
    const usage = task.usage;
    if (usage) {
      hasUsage = true;
      stat.metered = true;
      totalInput += usage.input;
      totalCached += usage.cached;
      totalCacheWrite += usage.cacheWrite;
      totalOutput += usage.output;
      stat.tokens += usageTokens(usage);
      if (usage.nanoUsd && /^\d+$/.test(usage.nanoUsd)) {
        hasPrice = true;
        const cost = BigInt(usage.nanoUsd);
        stat.cost += cost;
        totalCost += cost;
      } else stat.unknown = true;
    } else if (task.attemptCount > 0) stat.unknown = true;
    byAgent.set(task.agentId, stat);
  }
  const format = (cost: bigint) => {
    const scaled = (cost + 50_000n) / 100_000n;
    return `${scaled / 10_000n}.${String(scaled % 10_000n).padStart(4, "0")}`;
  };
  const rows = Array.from(byAgent, ([agent, stat]) => ({ agent, ...stat, usd: stat.unknown || !stat.metered ? "—" : format(stat.cost) }));
  const gaps = tasks.filter((row) => (row.attemptCount > 0 || row.usage) && !/^\d+$/.test(row.usage?.nanoUsd ?? "")).length;
  const totalUsd = !hasUsage || gaps ? "—" : format(totalCost);

  return (
    <div data-testid="fleet-usage-view" className="flex-1 overflow-y-auto p-5 space-y-5">
      <div className="flex items-center justify-between">
        <h2 className="text-sm font-semibold text-[var(--taomni-text)] inline-flex items-center gap-2">
          <Coins className="size-4" />
          {t("orchestration.usageTitle")}
        </h2>
      </div>

      <p className="text-xs text-[var(--taomni-text-muted)]">
        {t("orchestration.timeZone", { zone: Intl.DateTimeFormat().resolvedOptions().timeZone })}
        {gaps > 0 && <> · {t("orchestration.unmetered", { count: gaps })}</>}
      </p>
      {hasPrice && <p className="text-xs">{t("orchestration.usageKnown", { amount: format(totalCost) })}</p>}
      <section data-testid="usage-week" className="space-y-2 overflow-x-auto">
        <h3 className="text-xs font-medium">{t("orchestration.usageWeek")}</h3>
        <ol className="flex w-full min-w-max items-end gap-3 text-center text-xs">
          {week.map(({ date, count }) => (
            <li key={date.getTime()} className="flex flex-1 flex-col gap-1">
              <strong className="font-mono">{count?.toLocaleString() ?? "—"}</strong>
              <progress className="w-full min-w-12 max-w-28 self-center accent-[var(--taomni-accent)]"
                aria-label={date.toLocaleDateString()} aria-hidden={count === null} value={count ?? 0} max={peak} />
              {date.toLocaleDateString(undefined, { month: "numeric", day: "numeric" })}
            </li>
          ))}
        </ol>
      </section>
      <div className="grid grid-cols-2 gap-3 min-[900px]:grid-cols-5">
        {[
          { label: t("orchestration.usageTotalCost"), value: totalUsd === "—" ? "—" : `$${totalUsd}`, testId: "usage-total-usd" },
          { label: t("orchestration.usageInputTokens"), value: hasUsage ? totalInput.toLocaleString() : "—", testId: "usage-input-tokens" },
          { label: t("orchestration.usageCachedTokens"), value: hasUsage ? totalCached.toLocaleString() : "—", testId: "usage-cached-tokens" },
          { label: t("orchestration.usageCacheWriteTokens"), value: hasUsage ? totalCacheWrite.toLocaleString() : "—", testId: "usage-cache-write" },
          { label: t("orchestration.usageOutputTokens"), value: hasUsage ? totalOutput.toLocaleString() : "—", testId: "usage-output-tokens" },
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

      {!hasUsage && <p className="text-xs text-[var(--taomni-text-muted)]">{t("orchestration.noUsage")}</p>}

      <div className="rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)] overflow-x-auto">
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
                <td className="px-3 py-2 font-mono text-[var(--taomni-text-muted)]">{row.metered ? row.tokens.toLocaleString() : "—"}</td>
                <td className="px-3 py-2 font-mono text-right text-[var(--taomni-text)]">{row.usd === "—" ? "—" : `$${row.usd}`}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}
