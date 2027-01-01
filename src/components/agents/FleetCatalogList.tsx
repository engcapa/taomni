import { useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import type { PtyPreset } from "../../lib/orchestration/ptyReview";
import { catalogPlan, type CatalogLead } from "../../lib/orchestration/catalogPlan";
import { catalogPins, filterCatalog, type CatalogEntry, type CatalogFilter } from "../../lib/orchestration/agentCatalog";

type Status = CatalogFilter | "program" | "plan";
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
} as const satisfies Record<Status, string>;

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
  const [status, setStatus] = useState<Status>("all");
  const { choices, listed } = catalogPlan(agents, leads, programs, held ? selected : undefined);
  const visible = status === "program" || status === "plan"
    ? filterCatalog(agents, filter).filter((agent) => (status === "program" ? listed : choices).has(agent.id))
    : filterCatalog(agents, filter, status);
  const known = agents.filter((agent) => catalogPins.has(agent.id));
  const count = (boundary: CatalogFilter) => filterCatalog(known, "", boundary).length;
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
  }, [filter, status]);

  return <div className="space-y-1">
    <p className="break-words text-[var(--taomni-text-muted)]" data-testid="fleet-catalog-coverage">
      {t("orchestration.catalogCoverage", {
        known: known.length, total: catalogPins.size, managed: count("managed_prerequisites"),
        local: count("local_inspection"), blocked: count("not_dispatchable"), legacy: count("legacy"),
      })}
    </p>
    <label className="block">
      <span>{t("orchestration.catalogByStatus")}</span>
      <select className="taomni-input w-full" value={status} data-testid="fleet-catalog-status"
        onChange={(event) => {
          const value = event.target.value;
          if (Object.hasOwn(states, value)) setStatus(value as Status);
        }}>
        {Object.entries(states).map(([key, label]) => <option key={key} value={key}>{t(label)}</option>)}
      </select>
    </label>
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
          else onClose();
        }} />
    </label>
    <p role="status" data-testid="fleet-catalog-count" className="text-[var(--taomni-text-muted)]">
      {visible.length ? t("orchestration.catalogFound", { shown: visible.length, total: agents.length })
        : status === "plan" && !choices.size ? t("orchestration.catalogPlanEmpty")
        : status === "program" && !listed.size ? t("orchestration.catalogProgramEmpty")
        : t("orchestration.catalogEmpty")}
      {status === "plan" && visible.length > 0 && <span className="block">{t("orchestration.catalogPlanHint")}</span>}
    </p>
    {visible.length > 0 && <ul ref={list} tabIndex={0} data-testid="fleet-catalog-rows"
      aria-label={t("orchestration.checkCatalog")}
      className="max-h-40 overflow-y-auto rounded border border-[var(--taomni-card-border)]">
      {visible.map((agent) => <li key={agent.id}
        aria-current={((agent.name === selected || agent.id === selected) && choices.has(agent.id) && agent.transport !== "pty") || undefined}
        className="flex flex-wrap justify-between gap-1 px-2 py-1 aria-[current=true]:bg-[var(--taomni-selected)]">
        <span>{agent.name}</span>
        <span className="break-words text-[var(--taomni-text-muted)]">{agent.id}</span>
        <span>{agent.tier} · {agent.transport} · {t(states[agent.support])}</span>
        <span>{t(states[agent.executionBoundary])}
          {!agent.declaredBoundary && <span> · {t(states.legacy)}</span>}
        </span>
        {listed.has(agent.id) && <span className="break-all">
          {t(selected !== "pty:" + agent.id ? "orchestration.catalogConfiguredPty"
            : choices.has(agent.id) ? "orchestration.catalogSelectedPty" : "orchestration.catalogHeldPty",
            { version: listed.get(agent.id)! })}
        </span>}
      </li>)}
    </ul>}
  </div>;
}
