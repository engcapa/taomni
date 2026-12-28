import { useEffect } from "react";
import { FleetBillingImport } from "./FleetBillingImport";
import { observedWeek, usageTokens } from "./usageTokens";
import { AlertTriangle, Coins, Cpu, RefreshCw } from "lucide-react";
import { useT } from "../../lib/i18n";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { useOrchestrationStore, type UsageRange } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

interface FleetUsageViewProps {
  tasks: OrchestrationTask[];
}

export function FleetUsageView({ tasks }: FleetUsageViewProps) {
  const t = useT();
  const capabilities = useOrchestrationStore((s) => s.capabilities);
  const generation = useOrchestrationStore((s) => s.generation);
  const epoch = useVaultStore((s) => s.securityEpoch);
  const locked = useVaultStore((s) => s.state === "locked" || s.transitionPending || s.requiresUnlock);
  const main = useOrchestrationStore((s) => s.windowLabel === "main");
  const connected = useOrchestrationStore((s) => s.connected);
  const usageSummary = useOrchestrationStore((s) => s.usageSummary);
  const usageRange = useOrchestrationStore((s) => s.usageRange);
  const usageSource = useOrchestrationStore((s) => s.usageSource);
  const usageLoading = useOrchestrationStore((s) => s.usageLoading);
  const fetchUsageSummary = useOrchestrationStore((s) => s.fetchUsageSummary);
  const refreshUsagePricing = useOrchestrationStore((s) => s.refreshUsagePricing);
  const hasLedgerCapability = capabilities.includes("usage-ledger");

  useEffect(() => {
    if (hasLedgerCapability && connected) {
      void fetchUsageSummary();
    }
  }, [hasLedgerCapability, connected, fetchUsageSummary]);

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
  const useLedger = Boolean(usageSummary && usageSummary.totalTokens > 0);
  const rows = useLedger && usageSummary
    ? usageSummary.byModel.map((m) => {
        const tokens = m.totalTokens ?? m.tokens;
        return {
          agent: m.model,
          tasks: m.records,
          tokens: tokens ?? 0,
          metered: typeof tokens === "number" && Number.isFinite(tokens) && tokens >= 0,
          // Legacy Core rows do not carry per-model gap counts. Keep them
          // readable, but don't promote an unknown estimate to a known price.
          usd: m.pricingGaps === 0 && m.estimatedDisplayUsd ? m.estimatedDisplayUsd : "—",
        };
      })
    : Array.from(byAgent, ([agent, stat]) => ({
        agent,
        ...stat,
        usd: stat.unknown || !stat.metered ? "—" : format(stat.cost),
      }));
  const gaps = useLedger && usageSummary
    ? usageSummary.pricingGapCount
    : tasks.filter((row) => (row.attemptCount > 0 || row.usage) && !/^\d+$/.test(row.usage?.nanoUsd ?? "")).length;
  const totalUsd = useLedger && usageSummary
    ? (usageSummary.pricingGapCount > 0 ? "—" : usageSummary.knownEstimatedDisplayUsd)
    : (!hasUsage || gaps ? "—" : format(totalCost));
  const displayInput = useLedger && usageSummary ? usageSummary.totalNonCachedInput : totalInput;
  const displayCached = useLedger && usageSummary ? usageSummary.totalCacheRead : totalCached;
  const displayCacheWrite = useLedger && usageSummary ? usageSummary.totalCacheWrite : totalCacheWrite;
  const displayOutput = useLedger && usageSummary ? usageSummary.totalOutput : totalOutput;
  const displayHasUsage = useLedger || hasUsage;

  const ranges: { id: UsageRange; label: string }[] = [
    { id: "7d", label: t("orchestration.usageRange7d") },
    { id: "30d", label: t("orchestration.usageRange30d") },
    { id: "92d", label: t("orchestration.usageRange92d") },
    { id: "all", label: t("orchestration.usageRangeAll") },
  ];

  return (
    <div data-testid="fleet-usage-view" className="flex-1 overflow-y-auto p-5 space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-sm font-semibold text-[var(--taomni-text)] inline-flex items-center gap-2">
          <Coins className="size-4" />
          {t("orchestration.usageTitle")}
        </h2>
        <div className="flex flex-wrap items-center gap-2">
          <div className="inline-flex rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)] p-0.5 text-ui-small">
            {ranges.map((r) => (
              <button
                key={r.id}
                type="button"
                data-testid={`usage-range-${r.id}`}
                aria-pressed={usageRange === r.id}
                disabled={!connected}
                onClick={() => void fetchUsageSummary(r.id, usageSource)}
                className={`rounded px-2 py-0.5 ${
                  usageRange === r.id
                    ? "bg-[var(--taomni-accent)] text-white font-medium"
                    : "text-[var(--taomni-text-muted)] hover:bg-[var(--taomni-hover)]"
                }`}
              >
                {r.label}
              </button>
            ))}
          </div>
          <select
            aria-label={t("orchestration.usageSourceAll")}
            data-testid="usage-source-filter"
            disabled={!connected}
            value={usageSource}
            onChange={(e) => void fetchUsageSummary(usageRange, e.target.value)}
            className="rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)] px-2 py-1 text-xs text-[var(--taomni-text)]"
          >
            <option value="all">{t("orchestration.usageSourceAll")}</option>
            <option value="claude_jsonl">{t("orchestration.usageSourceClaude")}</option>
            <option value="codex_jsonl">{t("orchestration.usageSourceCodex")}</option>
            <option value="realtime_provisional">{t("orchestration.usageSourceAcp")}</option>
          </select>
          <Button
            data-testid="usage-pricing-refresh"
            disabled={!connected || usageLoading}
            onClick={() => void refreshUsagePricing()}
            className="inline-flex items-center gap-1 px-2 py-1 text-ui-small"
          >
            <RefreshCw className={`size-3 ${usageLoading ? "animate-spin" : ""}`} />
            {t("orchestration.usagePricingRefresh")}
          </Button>
        </div>
      </div>

      {hasLedgerCapability && main && connected && !locked && <FleetBillingImport generation={generation} key={JSON.stringify([generation, epoch])} />}
      {(usageSummary?.pricingStale || usageSummary?.pricingUnverified) && (
        <div
          role="status"
          data-testid="usage-pricing-stale-banner"
          className="flex flex-wrap items-center justify-between gap-2 rounded border border-[var(--taomni-warning-border)] bg-[var(--taomni-warning-bg)] px-3 py-2 text-ui-small text-[var(--taomni-warning-text)]"
        >
          <span className="inline-flex min-w-0 items-start gap-1.5">
            <AlertTriangle className="size-3.5 shrink-0" />
            <span>
              {usageSummary?.pricingUnverified && t("orchestration.usagePricingUnverified")}
              {usageSummary?.pricingUnverified && usageSummary?.pricingStale && " "}
              {usageSummary?.pricingStale && t("orchestration.usagePricingStale")}
            </span>
          </span>
          <Button
            data-testid="usage-pricing-retry"
            disabled={!connected || usageLoading}
            onClick={() => void refreshUsagePricing()}
            className="px-2 py-0.5 text-ui-small"
          >
            {t("orchestration.usagePricingRefresh")}
          </Button>
        </div>
      )}

      <p className="text-xs text-[var(--taomni-text-muted)]">
        {t("orchestration.timeZone", { zone: Intl.DateTimeFormat().resolvedOptions().timeZone })}
        {usageSummary && (
          <> · {t("orchestration.usagePricingVersion", { version: usageSummary.pricingVersion })}</>
        )}
        {gaps > 0 && <> · {t("orchestration.unmetered", { count: gaps })}</>}
        {usageSummary && usageSummary.advisorRecordCount > 0 && (
          <> · {t("orchestration.usageAdvisorCount", { count: usageSummary.advisorRecordCount })}</>
        )}
      </p>
      {(hasPrice || useLedger) && (
        <p className="text-xs">
          {t("orchestration.usageKnown", {
            amount: useLedger && usageSummary ? usageSummary.knownEstimatedDisplayUsd : format(totalCost),
          })}
          {useLedger && usageSummary && usageSummary.knownReportedNanoUsd !== "0" && (
            <> · {t("orchestration.usageReportedCost", { amount: usageSummary.knownReportedDisplayUsd })}</>
          )}
        </p>
      )}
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
          { label: t("orchestration.usageInputTokens"), value: displayHasUsage ? displayInput.toLocaleString() : "—", testId: "usage-input-tokens" },
          { label: t("orchestration.usageCachedTokens"), value: displayHasUsage ? displayCached.toLocaleString() : "—", testId: "usage-cached-tokens" },
          { label: t("orchestration.usageCacheWriteTokens"), value: displayHasUsage ? displayCacheWrite.toLocaleString() : "—", testId: "usage-cache-write" },
          { label: t("orchestration.usageOutputTokens"), value: displayHasUsage ? displayOutput.toLocaleString() : "—", testId: "usage-output-tokens" },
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

      {!displayHasUsage && <p className="text-xs text-[var(--taomni-text-muted)]">{t("orchestration.noUsage")}</p>}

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
