import { useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { filterCatalog, type CatalogEntry } from "../../lib/orchestration/agentCatalog";

interface Props {
  agents: readonly CatalogEntry[];
  selected: string;
  onClose: () => void;
}

export function FleetCatalogList({ agents, selected, onClose }: Props) {
  const t = useT();
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState("");
  const [composing, setComposing] = useState(false);
  const list = useRef<HTMLUListElement>(null);
  const visible = filterCatalog(agents, filter);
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
  }, [filter]);

  const execution = (agent: CatalogEntry) => {
    if (agent.executionBoundary === "local_inspection") return t("orchestration.inspectOnly");
    if (agent.executionBoundary === "managed_prerequisites") return t("orchestration.managedPrerequisites");
    return t("orchestration.notDispatchable");
  };

  return <div className="space-y-1">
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
          else onClose();
        }} />
    </label>
    <p role="status" data-testid="fleet-catalog-count" className="text-[var(--taomni-text-muted)]">
      {visible.length ? t("orchestration.catalogFound", { shown: visible.length, total: agents.length })
        : t("orchestration.catalogEmpty")}
    </p>
    {visible.length > 0 && <ul ref={list} tabIndex={0} data-testid="fleet-catalog-rows"
      aria-label={t("orchestration.checkCatalog")}
      className="max-h-40 overflow-y-auto rounded border border-[var(--taomni-card-border)]">
      {visible.map((agent) => <li key={agent.id}
        aria-current={agent.name === selected || agent.id === selected || undefined}
        className="flex flex-wrap justify-between gap-1 px-2 py-1 aria-[current=true]:bg-[var(--taomni-selected)]">
        <span>{agent.name}</span>
        <span className="break-words text-[var(--taomni-text-muted)]">{agent.id}</span>
        <span>{agent.tier} · {agent.transport} · {execution(agent)}</span>
      </li>)}
    </ul>}
  </div>;
}
