import { useEffect, useId, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import type { PtyPreset } from "../../lib/orchestration/ptyReview";
import { catalogPlan, type CatalogLead } from "../../lib/orchestration/catalogPlan";
import {
  catalogPins, filterCatalog, presetTier, type CatalogEntry, type CatalogFilter, type CatalogTier,
} from "../../lib/orchestration/agentCatalog";

type Status = CatalogFilter | "program" | "programFollowup" | "programCapture" | "plan";
const states = {
  all: "orchestration.catalogAll",
  plan: "orchestration.catalogPlan",
  supported: "orchestration.catalogSupported",
  unverified: "orchestration.catalogUnverified",
  unsupported: "orchestration.catalogUnsupported",
  managed_prerequisites: "orchestration.managedPrerequisites",
  local_inspection: "orchestration.inspectOnly",
  not_dispatchable: "orchestration.notDispatchable",
  legacy: "orchestration.catalogLegacy",
  program: "orchestration.catalogProgram",
  programFollowup: "orchestration.catalogProgramFollowup",
  programCapture: "orchestration.catalogProgramCapture",
} as const satisfies Record<Status, string>;
const tiers = {
  all: "orchestration.catalogAllTiers",
  tier1: "orchestration.catalogTierOne",
  tier2: "orchestration.catalogTierTwo",
  tier3: "orchestration.catalogTierThree",
  other: "orchestration.catalogOther",
} as const satisfies Record<CatalogTier, string>;
const limits = {
  tier1: "orchestration.catalogTierOneHint",
  tier2: "orchestration.catalogTierTwoHint",
  tier3: "orchestration.catalogTierThreeHint",
  other: "orchestration.catalogOtherHint",
} as const;

interface Props {
  agents: readonly CatalogEntry[];
  selected: string;
  programs?: readonly PtyPreset[];
  leads: readonly CatalogLead[];
  held?: boolean;
  onClose: () => void;
}

export function FleetCatalogList({ agents, selected, programs, leads, held, onClose }: Props) {
  const t = useT();
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState("");
  const [composing, setComposing] = useState(false);
  const list = useRef<HTMLUListElement>(null);
  const coverage = useId();
  const [status, setStatus] = useState<Status>("all");
  const [tier, setTier] = useState<CatalogTier>("all");
  const { choices, listed } = catalogPlan(agents, leads, programs, held ? selected : undefined);
  const group = filterCatalog(agents, "", "all", tier);
  const plans = group.filter((agent) => choices.has(agent.id));
  const byProgram = status === "program" || status === "programFollowup" || status === "programCapture";
  const configured = byProgram ? group.filter((agent) => {
    const program = listed.get(agent.id);
    if (!program) return false;
    if (status === "programFollowup") return program.maxInputs > 1;
    if (status === "programCapture") return program.capture;
    return true;
  }) : [];
  const visible = byProgram ? filterCatalog(configured, filter)
    : status === "plan" ? filterCatalog(plans, filter) : filterCatalog(group, filter, status);
  const known = agents.filter((agent) => catalogPins.has(agent.id));
  const count = (boundary: CatalogFilter) => filterCatalog(known, "", boundary).length;
  const tierSize = (value: CatalogEntry["tier"]) => known.filter((agent) => agent.tier === value).length;
  const other = agents.length - known.length;
  const empty = !group.length ? "orchestration.catalogTierMissing"
    : status === "plan" && !choices.size ? "orchestration.catalogPlanEmpty"
    : byProgram && !listed.size ? "orchestration.catalogProgramEmpty"
    : status === "plan" && !plans.length ? "orchestration.catalogTierNoPlan"
    : byProgram && tier !== "tier3" && tier !== "all" ? "orchestration.catalogTierNoProgram"
    : status === "programFollowup" && !configured.length ? "orchestration.catalogNoFollowup"
    : status === "programCapture" && !configured.length ? "orchestration.catalogNoCapture"
    : "orchestration.catalogEmpty";
  useEffect(() => {
    if (composing || query === filter) return;
    if (!query) {
      setFilter("");
      return;
    }
    const timer = setTimeout(() => setFilter(query), 150);
    return () => clearTimeout(timer);
  }, [query, filter, composing]);

  useEffect(() => {
    if (list.current) list.current.scrollTop = 0;
  }, [filter, status, tier]);

  function programLimits(id: string) {
    const program = listed.get(id);
    if (!program) return null;
    const label = selected !== "pty:" + id ? "orchestration.catalogConfiguredPty"
      : choices.has(id) ? "orchestration.catalogSelectedPty" : "orchestration.catalogHeldPty";
    return <span className="basis-full break-words">
      <span className="block break-all">{t(label, { version: program.version })}</span>
      {program.maxInputs === 1 ? t("orchestration.catalogObjectiveOnly")
        : t("orchestration.catalogInputLimit", { max: program.maxInputs })}
      {" · "}{t(program.viewport ? "orchestration.catalogViewport" : "orchestration.catalogNoViewport")}
      {" · "}{t(program.capture ? "orchestration.catalogCapture" : "orchestration.catalogCaptureMissing")}
    </span>;
  }

  return <div className="space-y-1">
    <p id={coverage} className="break-words text-[var(--taomni-text-muted)]" data-testid="fleet-catalog-coverage">
      {t("orchestration.catalogCoverage", {
        known: known.length, total: catalogPins.size, managed: count("managed_prerequisites"),
        local: count("local_inspection"), blocked: count("not_dispatchable"), legacy: count("legacy"),
      })}
      <span className="block">{t("orchestration.catalogTierTotals", {
        one: tierSize("tier1"), two: tierSize("tier2"), three: tierSize("tier3"),
      })}{other > 0 && <> · {t(tiers.other)} ({other})</>}</span>
    </p>
    <div className="flex flex-wrap items-end gap-2">
      <label className="min-w-0 flex-1 basis-36">
        <span>{t("orchestration.catalogByTier")}</span>
        <select className="taomni-input w-full" value={tier} aria-describedby={coverage} data-testid="fleet-catalog-tier"
          onChange={(event) => {
            const value = event.target.value;
            if (Object.hasOwn(tiers, value) && (value !== "other" || other)) setTier(value as CatalogTier);
          }}>
          {Object.entries(tiers).map(([key, label]) => key === "other" && !other ? null
            : <option key={key} value={key}>{t(label)}</option>)}
        </select>
      </label>
      <label className="min-w-0 flex-1 basis-72">
        <span>{t("orchestration.catalogByStatus")}</span>
        <select className="taomni-input w-full" value={status} data-testid="fleet-catalog-status"
          onChange={(event) => {
            const value = event.target.value;
            if (Object.hasOwn(states, value)) setStatus(value as Status);
          }}>
          {Object.entries(states).map(([key, label]) => <option key={key} value={key}>{t(label)}</option>)}
        </select>
      </label>
    </div>
    <label className="block">
      <span>{t("orchestration.catalogQuery")}</span>
      <input type="search" className="taomni-input w-full" data-testid="fleet-catalog-query"
        autoComplete="off" spellCheck={false} maxLength={96} value={query}
        onChange={(e) => setQuery(e.target.value)}
        onCompositionStart={() => setComposing(true)}
        onCompositionEnd={(e) => { setQuery(e.currentTarget.value); setComposing(false); }}
        onKeyDown={(e) => {
          if (composing || e.nativeEvent.isComposing || e.keyCode === 229) {
            if (e.key === "Escape") e.preventDefault();
            if (e.key === "Enter" || e.key === "Escape") e.stopPropagation();
            return;
          }
          if (e.key !== "Enter" && e.key !== "Escape") return;
          e.preventDefault();
          e.stopPropagation();
          if (e.key === "Enter") setFilter(query);
          else if (query || filter) { setQuery(""); setFilter(""); }
          else if (status !== "all") setStatus("all");
          else if (tier !== "all") setTier("all");
          else onClose();
        }} />
    </label>
    <p role="status" data-testid="fleet-catalog-count" className="text-[var(--taomni-text-muted)]">
      {visible.length ? t("orchestration.catalogFound", { shown: visible.length, total: agents.length }) : t(empty)}
      {tier !== "all" && group.length > 0 && <span className="block">
        {tier !== "other" && t("orchestration.catalogTierChoices", {
          tier: t(tiers[tier]), listed: group.length, choices: plans.length,
        }) + " · "}
        {t(limits[tier])}
      </span>}
      {status === "plan" && visible.length > 0 && <span className="block">{t("orchestration.catalogPlanHint")}</span>}
      {byProgram && visible.length > 0 && <span className="block">
        {t("orchestration.catalogProgramMatches", {
          matched: visible.length, choices: visible.filter((agent) => choices.has(agent.id)).length,
        })}
      </span>}
      {visible.some((agent) => listed.has(agent.id)) && <span className="block">{t("orchestration.catalogProgramLimits")}</span>}
    </p>
    {visible.length > 0 && <ul ref={list} tabIndex={0} data-testid="fleet-catalog-rows"
      aria-label={t("orchestration.checkCatalog")}
      className="max-h-40 overflow-y-auto rounded border border-[var(--taomni-card-border)]">
      {visible.map((agent) => <li key={agent.id}
        aria-current={((agent.name === selected || agent.id === selected) && choices.has(agent.id) && agent.transport !== "pty") || undefined}
        className="flex flex-wrap justify-between gap-1 px-2 py-1 aria-[current=true]:bg-[var(--taomni-selected)]">
        <span>{agent.name}</span>
        <span className="break-words text-[var(--taomni-text-muted)]">{agent.id}</span>
        <span>{t(tiers[presetTier(agent)])} · {agent.transport}
          {catalogPins.has(agent.id) && <> · {t(states[agent.support])}</>}
        </span>
        <span>{agent.declaredBoundary ? t(states[agent.executionBoundary]) : <>
          {t(states.legacy)}
          {agent.executionBoundary === "not_dispatchable" && <> · {t(states.not_dispatchable)}</>}
        </>}</span>
        {programLimits(agent.id)}
      </li>)}
    </ul>}
  </div>;
}
