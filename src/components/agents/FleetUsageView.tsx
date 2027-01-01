import { FleetMessagesCoverage } from "./FleetMessagesCoverage";
import { FleetCostReport } from "./FleetCostReport";
import { FleetUsageRange } from "./FleetUsageRange";
import { ledgerWeek, pendingUsage } from "../../lib/orchestration/usageCalendar";
import { useEffect } from "react";
import { mayReviewAttribution, showingUsage } from "../../stores/usageLedgerContext";
import { mayRefreshPricing } from "../../stores/usagePricingActions";
import { PricingNotice } from "./FleetPricingRoute";
import { FleetSubscriptionBalance } from "./FleetSubscriptionBalance";
import { FleetBillingImport } from "./FleetBillingImport";
import { observedWeek, usageTokens } from "./usageTokens";
import { AlertTriangle, Coins, Cpu, RefreshCw } from "lucide-react";
import { useT } from "../../lib/i18n";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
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
  const attributionEpoch = useOrchestrationStore((s) => s.usageAttributionEpoch);
  const failed = useOrchestrationStore((s) => s.usageFailed);
  const pricingBusy = useOrchestrationStore((s) => s.pricingStatus === "pending");
  const pricingRevision = useOrchestrationStore((s) => s.pricingRevision);
  const pricingAllowed = useOrchestrationStore(mayRefreshPricing);
  const usageLoading = useOrchestrationStore((s) => s.usageLoading);
  const fetchUsageSummary = useOrchestrationStore((s) => s.fetchUsageSummary);
  const refreshUsagePricing = useOrchestrationStore((s) => s.refreshUsagePricing);
  const hasLedgerCapability = capabilities.includes("usage-ledger");
  const revision = useOrchestrationStore((s) => s.usageReviewRevision);
  const visible = useOrchestrationStore(showingUsage);
  const reviewEpoch = useOrchestrationStore(mayReviewAttribution) ? epoch : null;
  function updatePrices() {
    if (pricingBusy || !pricingAllowed || usageLoading) return;
    void refreshUsagePricing(undefined, pricingRevision);
  }

  useEffect(() => {
    if (hasLedgerCapability && connected && visible) {
      void fetchUsageSummary(undefined, undefined, revision);
    }
  }, [hasLedgerCapability, connected, fetchUsageSummary, revision, visible]);

  const byAgent = new Map<string, { tasks: number; tokens: number; cost: bigint; unknown: boolean; metered: boolean }>();
  let totalInput = 0;
  let totalCached = 0;
  let totalCacheWrite = 0;
  let totalOutput = 0;
  let totalCost = 0n;
  const useLedger = hasLedgerCapability || !!usageSummary;
  const week = useLedger && usageSummary ? ledgerWeek(usageSummary) : observedWeek(useLedger ? [] : tasks);
  const peak = Math.max(1, ...week.map((day) => day.count ?? 0));
  let hasUsage = false;
  let hasPrice = false;
  for (const task of useLedger ? [] : tasks) {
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
  const excludedCounters = (usageSummary?.codexBaselines ?? 0) + (usageSummary?.codexConflicts ?? 0);
  const hasRecords = !!usageSummary?.byModel.some((m) => m.records > 0);
  const attribution = reviewEpoch !== null && attributionEpoch === reviewEpoch && connected && !failed && !usageLoading
    && usageSummary?.calendar && usageSummary.dispatchAttribution?.generation === generation
    ? usageSummary.dispatchAttribution : undefined;
  const pending = attribution && usageSummary && pendingUsage(usageSummary);
  const pendingNote = pending === "ordinary" ? t("orchestration.usagePendingExplanation")
    : pending === "mixed" ? t("orchestration.usagePendingMixed")
    : pending === "uncertain" ? t("orchestration.usagePendingUncertain") : null;
  const knownEstimate = usageSummary && (usageSummary.estimatedRecords ?? Number(hasRecords)) > 0;
  const reported = usageSummary && (usageSummary.reportedRecords ?? Number(usageSummary.knownReportedNanoUsd !== "0")) > 0;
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
    : useLedger ? 0 : tasks.filter((row) => (row.attemptCount > 0 || row.usage) && !/^\d+$/.test(row.usage?.nanoUsd ?? "")).length;
  const totalUsd = useLedger && usageSummary
    ? (!knownEstimate || usageSummary.pricingGapCount > 0 ? "—" : usageSummary.knownEstimatedDisplayUsd)
    : (!hasUsage || gaps ? "—" : format(totalCost));
  const displayInput = useLedger && usageSummary ? usageSummary.totalNonCachedInput : totalInput;
  const displayCached = useLedger && usageSummary ? usageSummary.totalCacheRead : totalCached;
  const displayCacheWrite = useLedger && usageSummary ? usageSummary.totalCacheWrite : totalCacheWrite;
  const displayOutput = useLedger && usageSummary ? usageSummary.totalOutput : totalOutput;
  const displayHasUsage = useLedger ? hasRecords : hasUsage;

  return (
    <div data-testid="fleet-usage-view" className="flex-1 overflow-y-auto p-5 space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-sm font-semibold text-[var(--taomni-text)] inline-flex items-center gap-2">
          <Coins className="size-4" />
          {t("orchestration.usageTitle")}
        </h2>
        <div className="flex flex-wrap items-center gap-2">
          <FleetUsageRange range={usageRange} disabled={!connected}
            onChoose={(range) => void fetchUsageSummary(range, usageSource, revision)} />
          <select
            aria-label={t("orchestration.usageSourceAll")}
            data-testid="usage-source-filter"
            disabled={!connected}
            value={usageSource}
            onChange={(e) => void fetchUsageSummary(usageRange, e.target.value, revision)}
            className="rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)] px-2 py-1 text-xs text-[var(--taomni-text)]"
          >
            <option value="all">{t("orchestration.usageSourceAll")}</option>
            <option value="claude_jsonl">{t("orchestration.usageSourceClaude")}</option>
            <option value="codex_jsonl">{t("orchestration.usageSourceCodex")}</option>
            <option value="realtime_provisional">{t("orchestration.usageSourceAcp")}</option>
          </select>
          <Button
            data-testid="usage-pricing-refresh"
            disabled={!pricingAllowed || usageLoading}
            busy={pricingBusy} onClick={() => void updatePrices()}
            className="inline-flex items-center gap-1 px-2 py-1 text-ui-small"
          >
            <RefreshCw className={`size-3 ${usageLoading ? "animate-spin" : ""}`} />
            {t("orchestration.usagePricingRefresh")}
          </Button>
        </div>
      </div>

      {hasLedgerCapability && main && connected && !locked && <FleetBillingImport generation={generation} key={JSON.stringify([generation, epoch])} />}
      {hasLedgerCapability && capabilities.includes("billing.subscription") && main && connected && !locked && generation
        && <FleetSubscriptionBalance generation={generation} epoch={epoch} key={JSON.stringify(["subscription", generation, epoch])} />}
      {hasLedgerCapability && main && connected && !locked && <FleetCostReport generation={generation} epoch={epoch} key={JSON.stringify(["cost", generation, epoch])} />}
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
            disabled={!pricingAllowed || usageLoading}
            busy={pricingBusy} onClick={() => void updatePrices()}
            className="px-2 py-0.5 text-ui-small"
          >
            {t("orchestration.usagePricingRefresh")}
          </Button>
        </div>
      )}

      {pricingAllowed && <PricingNotice />}
      {failed && useLedger && <div role="alert" className="flex flex-wrap items-center gap-2 text-ui-small">
        <span data-testid="usage-calendar-error">{t("orchestration.usageRangeError")}</span>
        <Button data-testid="usage-calendar-retry" disabled={!connected} busy={usageLoading}
          onClick={() => void fetchUsageSummary(undefined, undefined, revision)}>{t("orchestration.usageReload")}</Button>
      </div>}
      {usageSummary?.calendar && <p data-testid="usage-calendar-window" className="text-ui-small">
        {t("orchestration.usageCalendar", { start: usageSummary.calendar.startDate ?? t("orchestration.usageRangeAll"),
          end: usageSummary.calendar.endDate, zone: usageSummary.calendar.zone })}
      </p>}
      <p className="text-xs text-[var(--taomni-text-muted)]">
        {!usageSummary?.calendar && t("orchestration.timeZone", { zone: Intl.DateTimeFormat().resolvedOptions().timeZone })}
        {usageSummary && (
          <> · {t("orchestration.usagePricingVersion", { version: usageSummary.pricingVersion })}</>
        )}
        {gaps > 0 && <> · {t(useLedger ? "orchestration.usageRecordGaps" : "orchestration.unmetered", { count: gaps })}</>}
        {usageSummary && usageSummary.advisorRecordCount > 0 && (
          <> · {t("orchestration.usageAdvisorCount", { count: usageSummary.advisorRecordCount })}</>
        )}
      </p>
      {(hasPrice || knownEstimate || reported) && (
        <p className="flex flex-wrap gap-2 text-xs">
          {(hasPrice || knownEstimate) && <span>{t("orchestration.usageKnown", {
            amount: usageSummary ? usageSummary.knownEstimatedDisplayUsd : format(totalCost),
          })}</span>}
          {reported && usageSummary && <span>{t("orchestration.usageReportedCost", {
            amount: usageSummary.knownReportedDisplayUsd,
          })}</span>}
        </p>
      )}
      {usageSummary?.calendar && hasRecords && <div data-testid="usage-meter-evidence" className="space-y-1 text-ui-small">
        <p>{t("orchestration.usageIncluded", {
          hour: (usageSummary.totalCacheWriteOneHour ?? 0).toLocaleString(),
          reasoning: usageSummary.totalReasoning.toLocaleString(),
          ambiguous: usageSummary.ambiguousCount,
        })}</p>
        {!!usageSummary.codexSnapshots && (
          <p data-testid="usage-codex-snapshots">
            {t("orchestration.usageCodexSnapshots", { count: usageSummary.codexSnapshots })}
          </p>
        )}
        {excludedCounters > 0 && (
          <p data-testid="usage-counter-gaps" className="text-[var(--taomni-warning-text)]">
            {t("orchestration.usageCounterGaps", {
              base: usageSummary.codexBaselines ?? 0, conflicts: usageSummary.codexConflicts ?? 0,
            })}
          </p>
        )}
        <FleetMessagesCoverage report={usageSummary} />
        <p data-testid="usage-cache-lifetimes">
          {usageSummary.totalCacheWriteUnclassified == null || usageSummary.cacheWriteConflictRecords == null
            ? t("orchestration.usageLegacyDuration")
            : t("orchestration.usageLifetimes", {
              short: (usageSummary.totalCacheWrite - (usageSummary.totalCacheWriteOneHour ?? 0)
                - usageSummary.totalCacheWriteUnclassified).toLocaleString(),
              unknown: usageSummary.totalCacheWriteUnclassified.toLocaleString(),
              conflicts: usageSummary.cacheWriteConflictRecords.toLocaleString(),
            })}
        </p>
        {!!usageSummary.responsesPriceGapRecords && (
          <p data-testid="usage-response-price-gap">
            {t("orchestration.usageResponsePriceGap", { count: usageSummary.responsesPriceGapRecords })}
          </p>
        )}
        {!!usageSummary.messagesPriceGapRecords && (
          <p data-testid="usage-service-price-gap">
            {t("orchestration.usageServicePriceGap", { count: usageSummary.messagesPriceGapRecords })}
          </p>
        )}
        {!!usageSummary.cacheWritePriceGapRecords && (
          <p data-testid="usage-cache-price-gap">
            {t("orchestration.usageCachePriceGap", { count: usageSummary.cacheWritePriceGapRecords })}
          </p>
        )}
        <p>{t("orchestration.usageEvidenceCounts", { estimated: usageSummary.estimatedRecords ?? 0,
          reported: usageSummary.reportedRecords ?? 0, fallback: usageSummary.fallbackRecords ?? 0 })}</p>
      </div>}
      {attribution && hasRecords && (
        <div data-testid="usage-dispatch-attribution" role="status" aria-live="polite" className="space-y-1 text-ui-small">
          <p>{t("orchestration.usageLinked", { count: attribution.linkedRecords,
            tokens: attribution.linkedTokens.toLocaleString() })}</p>
          <p>{t("orchestration.usageUnassigned", { count: attribution.unassignedRecords,
            tokens: attribution.unassignedTokens.toLocaleString() })}</p>
          <p>{t("orchestration.usageDisputed", { count: attribution.disputedRecords,
            tokens: attribution.disputedTokens.toLocaleString() })}</p>
          {(pendingNote || attribution.disputedRecords > 0) && (
            <div data-testid="usage-dispatch-warning" className="text-[var(--taomni-warning-text)]">
              {pendingNote && <p>{pendingNote}</p>}
              {attribution.disputedRecords > 0 && <p>{t("orchestration.usageDisputeExplanation")}</p>}
            </div>
          )}
        </div>
      )}
      <section data-testid="usage-week" className="space-y-2 overflow-x-auto">
        <h3 className="text-xs font-medium">{t("orchestration.usageWeek")}</h3>
        <ol className="flex w-full min-w-max items-end gap-3 text-center text-xs">
          {week.map(({ date, count }) => (
            <li key={date.getTime()} className="flex flex-1 flex-col gap-1">
              <strong className="font-mono">{count?.toLocaleString() ?? "—"}</strong>
              <progress className="w-full min-w-12 max-w-28 self-center accent-[var(--taomni-accent)]"
                aria-label={date.toLocaleDateString(undefined, { timeZone: useLedger && usageSummary ? "UTC" : undefined })} aria-hidden={count === null} value={count ?? 0} max={peak} />
              {date.toLocaleDateString(undefined, { month: "numeric", day: "numeric", timeZone: useLedger && usageSummary ? "UTC" : undefined })}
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

      {usageLoading && <p role="status" className="text-ui-small">{t("orchestration.usageRangeLoading")}</p>}
      {!displayHasUsage && !usageLoading && !failed && <p className="text-xs text-[var(--taomni-text-muted)]">{t("orchestration.noUsage")}</p>}

      <div className="rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)] overflow-x-auto">
        <table className="w-full text-left text-xs">
          <thead className="border-b border-[var(--taomni-card-border)] text-[var(--taomni-text-muted)]">
            <tr>
              <th className="px-3 py-2 font-medium">{t(useLedger ? "orchestration.usageModelHeading" : "orchestration.usageAgentColumn")}</th>
              <th className="px-3 py-2 font-medium">{t(useLedger ? "orchestration.usageRecordsHeading" : "orchestration.usageTasksColumn")}</th>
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
