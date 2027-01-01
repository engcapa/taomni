import { useRef, useState, type KeyboardEvent } from "react";
import { useVaultStore } from "../../stores/vaultStore";
import { revealRun, runKey, useFeedQuery, useFeedView } from "./feedView";
import { linkMatch, noLinks } from "../../lib/orchestration/feedLinks";
import { visibleRegistry } from "../../stores/feedLinkOwner";
import { FleetFeedLinks } from "./FleetFeedLinks";
import { TaskFlowSummary } from "./FleetTaskFlow";
import { blockingGates } from "../../lib/orchestration/taskFlow";
import { visibleTaskFlows } from "../../stores/taskFlowOwner";
import { FleetRunTree, type FeedRow } from "./FleetRunTree";
import { Button } from "../ui/Button";
import { AlertTriangle, CheckCircle2, Clock, GitBranch, HelpCircle, Play, Search, ShieldAlert } from "lucide-react";
import { useT } from "../../lib/i18n";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { useOrchestrationStore, type FeedFilter } from "../../stores/orchestrationStore";
import { SectionTabs, sectionTab } from "../ui/SectionTabs";

export function FleetInbox({ docked }: { docked?: boolean }) {
  const store = useOrchestrationStore();
  const owner = useFeedView((s) => s.owner);
  return <FleetFeedList key={owner}
    docked={docked}
    tasks={store.tasks}
    selectedTaskId={store.selectedTaskId}
    filter={store.filter}
    searchQuery={store.searchQuery}
    onSelectTask={store.selectTask}
    onFilterChange={store.setFilter}
    onSearchChange={store.setSearchQuery}
  />;
}

interface FleetFeedListProps {
  docked?: boolean;
  tasks: OrchestrationTask[];
  selectedTaskId: string | null;
  filter: FeedFilter;
  searchQuery: string;
  onSelectTask: (taskId: string) => void;
  onFilterChange: (filter: FeedFilter) => void;
  onSearchChange: (q: string) => void;
}

export function taskNeedsAction(task: OrchestrationTask): boolean {
  return (
    task.state === "waiting_input" ||
    task.uiKind === "approve" ||
    task.uiKind === "ask" ||
    task.uiKind === "handoff" ||
    task.uiKind === "unknown"
  );
}

export function taskIsSettled(task: OrchestrationTask): boolean {
  return (
    task.state === "completed" ||
    task.state === "failed" ||
    task.state === "cancelled" ||
    task.state === "circuit_broken"
  );
}

export function FleetFeedList({
  tasks,
  docked,
  selectedTaskId,
  filter,
  searchQuery,
  onSelectTask,
  onFilterChange,
  onSearchChange,
}: FleetFeedListProps) {
  const t = useT();
  const input = useRef<HTMLInputElement>(null);
  const [composing, setComposing] = useState<"query" | "run" | null>(null);
  const exact = useFeedView((s) => s.exact);
  const folded = useFeedView((s) => s.folded);
  const links = useFeedView((s) => s.links);
  const registry = useOrchestrationStore(visibleRegistry);
  const flows = useOrchestrationStore(visibleTaskFlows);
  const runId = useFeedQuery(exact, composing === "run").trim();
  const normalizedQuery = useFeedQuery(searchQuery, composing === "query").trim().toLowerCase();
  const locked = useVaultStore((s) => s.state === "locked" || s.requiresUnlock || s.transitionPending);
  const selected = tasks.find((task) => task.id === selectedTaskId);
  const current = selected?.runId;

  const clearField = (event: KeyboardEvent<HTMLInputElement>, clear: () => void) => {
    if (event.key !== "Escape" || !event.currentTarget.value || composing ||
      event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
    event.preventDefault();
    event.stopPropagation();
    clear();
  };

  const runs = useOrchestrationStore((s) => s.runs);
  const runMap = new Map(runs.map((run) => [run.id, run]));
  const groups = new Map<string, OrchestrationTask[]>();
  const matches = tasks.filter((task) => {
    if (runId && task.runId !== runId) return false;
    if (registry && !linkMatch(registry, links, task.id)) return false;
    if (filter === "action" && !taskNeedsAction(task)) return false;
    if (filter === "running" && task.state !== "running" && task.state !== "ready") return false;
    if (filter === "blocked" && !["pending", "blocked_dependency", "circuit_broken"].includes(task.state) &&
      task.uiKind !== "unknown" && !(task.state === "ready" && runMap.get(task.runId)?.state === "active" &&
        blockingGates(flows?.get(task.id)))) return false;
    if (filter === "done" && !taskIsSettled(task)) return false;
    if (!normalizedQuery) return true;
    if (normalizedQuery.startsWith("repo:")) {
      return runMap.get(task.runId)?.projectId.toLowerCase().includes(normalizedQuery.slice(5).trim());
    }
    return (
      task.title.toLowerCase().includes(normalizedQuery) ||
      task.id.toLowerCase().includes(normalizedQuery) ||
      task.agentId.toLowerCase().includes(normalizedQuery) ||
      task.branch.toLowerCase().includes(normalizedQuery)
    );
  });

  for (const task of matches) {
    const group = groups.get(task.runId) ?? [];
    group.push(task);
    groups.set(task.runId, group);
  }
  const rows: FeedRow[] = [];
  let position = 0;
  for (const [id, group] of groups) {
    const run = runMap.get(id);
    const key = runKey(id, run);
    const parent = rows.length;
    const expanded = !folded.has(key);
    rows.push({ kind: "run", key, name: run?.objective ?? (locked ? t("orchestration.runsSection") : id),
      id: locked ? "" : id, position: ++position, size: groups.size, expanded, count: group.length,
      current: group.some((task) => task.id === selectedTaskId) });
    if (expanded) group.forEach((task, index) => {
      rows.push({ kind: "task", key: JSON.stringify([key, task.id]), position: index + 1, size: group.length,
        task, current: task.id === selectedTaskId, parent });
    });
  }
  const actionCount = tasks.filter(taskNeedsAction).length;

  const badgeFor = (task: OrchestrationTask) => {
    if (task.uiKind === "approve") {
      return { label: t("orchestration.badgeApprove"), icon: <ShieldAlert className="size-3" />, tone: "text-[var(--taomni-warning-text)]" };
    }
    if (task.uiKind === "ask") {
      return { label: t("orchestration.badgeAsk"), icon: <HelpCircle className="size-3" />, tone: "text-[var(--taomni-info-text)]" };
    }
    if (task.uiKind === "handoff") {
      return { label: t("orchestration.badgeHandoff"), icon: <Clock className="size-3" />, tone: "text-[var(--taomni-protocol-violet)]" };
    }
    if (task.uiKind === "unknown" || task.failureReason === "EFFECT_UNKNOWN") {
      return { label: t("orchestration.badgeUnknown"), icon: <AlertTriangle className="size-3" />, tone: "text-[var(--taomni-danger-text)]" };
    }
    if (task.state === "failed" || task.state === "cancelled" || task.state === "circuit_broken") {
      const label = task.state === "failed" ? t("orchestration.statusFailed") :
        task.state === "cancelled" ? t("orchestration.statusCancelled") : t("orchestration.statusCircuitBroken");
      return { label, icon: <AlertTriangle className="size-3" />, tone: "text-[var(--taomni-danger-text)]" };
    }
    if (task.state === "ready") {
      return { label: t("orchestration.statusReady"), icon: <Clock className="size-3" />, tone: "text-[var(--taomni-text-muted)]" };
    }
    if (task.state === "completed") {
      return { label: t("orchestration.badgeDone"), icon: <CheckCircle2 className="size-3" />, tone: "text-[var(--taomni-success-text)]" };
    }
    if (task.state === "pending" || task.state === "blocked_dependency") {
      return { label: t("orchestration.badgeDependency"), icon: <Clock className="size-3" />, tone: "text-[var(--taomni-text-muted)]" };
    }
    return { label: t("orchestration.badgeWork"), icon: <Play className="size-3" />, tone: "text-[var(--taomni-success-text)]" };
  };

  function renderTask(task: OrchestrationTask) {
    const badge = badgeFor(task);
    const flow = flows?.get(task.id);
    return <>
      <div className="flex items-center justify-between gap-2">
        <span className="min-w-0 truncate font-mono text-ui-small text-[var(--taomni-text-muted)]" title={task.id}>{task.id}</span>
        <span className={`inline-flex shrink-0 items-center gap-1 text-ui-small font-medium ${badge.tone}`}>
          {badge.icon}
          {badge.label}
        </span>
      </div>
      <div className="mt-1 text-xs font-medium text-[var(--taomni-text)] line-clamp-2">{task.title}</div>
      <div className="mt-1.5 flex items-center justify-between gap-2 text-ui-small text-[var(--taomni-text-muted)]">
        <span className="truncate">{task.agentId}</span>
        <span className="inline-flex items-center gap-1 font-mono truncate">
          <GitBranch className="size-3 shrink-0" />
          {task.branch}
        </span>
      </div>
      {flow && <TaskFlowSummary task={task} run={runMap.get(task.runId)} flow={flow} />}
    </>;
  }

  return (
    <section
      data-testid="fleet-feed-list"
      className={`flex h-full ${docked ? "w-full" : "w-80 max-[1151px]:w-60 max-[701px]:w-full"} shrink-0 flex-col border-r border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)]`}
    >
      <div className="max-h-[68%] shrink-0 space-y-2 overflow-y-auto border-b border-[var(--taomni-card-border)] p-3">
        <div className="relative flex items-center">
          <Search className="pointer-events-none absolute left-2.5 size-3.5 text-[var(--taomni-text-muted)]" />
          <input ref={input} type="search" autoComplete="off"
            data-testid="fleet-feed-search"
            value={searchQuery}
            onCompositionStart={() => setComposing("query")}
            onCompositionEnd={() => setComposing(null)}
            onKeyDown={(event) => clearField(event, () => onSearchChange(""))}
            onChange={(e) => onSearchChange(e.target.value)}
            placeholder={t("orchestration.searchPlaceholder")}
            aria-label={t("orchestration.searchPlaceholder")}
            className="taomni-input w-full pl-8 pr-2 py-1 text-xs"
          />
        </div>
        <div className="flex flex-wrap items-center gap-1">
          <input type="search" autoComplete="off" spellCheck={false} disabled={locked}
            data-testid="fleet-feed-run-id" value={exact}
            placeholder={t("orchestration.feedRunId")} aria-label={t("orchestration.feedRunId")}
            className="taomni-input min-w-0 flex-[1_1_8rem] px-2 py-1 font-mono text-xs"
            onCompositionStart={() => setComposing("run")}
            onCompositionEnd={() => setComposing(null)}
            onKeyDown={(event) => clearField(event, () => useFeedView.setState({ exact: "" }))}
            onChange={(event) => useFeedView.setState({ exact: event.target.value })} />
          <Button data-testid="fleet-feed-run-current" disabled={locked || !current}
            title={t("orchestration.feedUseCurrent")} aria-label={t("orchestration.feedUseCurrent")}
            onClick={() => { if (current) revealRun(current, current); }}>
            {t("orchestration.feedCurrent")}
          </Button>
        </div>
        {!locked && registry && <FleetFeedLinks index={registry} />}
        {selected && rows.length > 0 && !matches.includes(selected) &&
          <p role="status" className="text-xs text-[var(--taomni-text-muted)]">{t("orchestration.feedOutside")}</p>}

        <SectionTabs className="flex flex-wrap gap-1" aria-label={t("orchestration.filters")}>
          {([
            { id: "all", label: t("orchestration.filterAll") },
            { id: "action", label: `${t("orchestration.filterAction")}${actionCount > 0 ? ` (${actionCount})` : ""}` },
            { id: "running", label: t("orchestration.filterRunning") },
            { id: "blocked", label: t("orchestration.blocked") },
            { id: "done", label: t("orchestration.filterDone") },
          ] as const).map((tab) => (
            <button
              key={tab.id}
              type="button"
              data-testid={`fleet-filter-${tab.id}`}
              {...sectionTab(filter === tab.id)}
              onClick={() => onFilterChange(tab.id)}
              className={`rounded px-2 py-1 text-xs transition-colors ${
                filter === tab.id
                  ? "bg-[var(--taomni-accent)] text-white font-medium"
                  : "text-[var(--taomni-text-muted)] hover:bg-[var(--taomni-hover)]"
              }`}
            >
              {tab.label}
            </button>
          ))}
        </SectionTabs>
      </div>

      {rows.length ? <FleetRunTree rows={rows} onSelect={onSelectTask} renderTask={renderTask} /> : (
        <div className="space-y-2 p-4 text-center">
          <p role="status" data-testid="fleet-feed-empty" className="text-xs text-[var(--taomni-text-muted)]">
            {t("orchestration.emptyTasks")}
          </p>
          {(searchQuery || exact || links.worktree || links.pullRequest || filter !== "all") && <Button data-testid="fleet-feed-reset" onClick={() => {
            onSearchChange("");
            onFilterChange("all");
            useFeedView.setState({ exact: "", links: noLinks, linksChanged: false });
            input.current?.focus();
          }}>{t("orchestration.feedReset")}</Button>}
        </div>
      )}
    </section>
  );
}
