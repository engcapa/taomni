import { AlertTriangle, CheckCircle2, Clock, GitBranch, HelpCircle, Play, Search, ShieldAlert, X } from "lucide-react";
import { useT } from "../../lib/i18n";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import type { FeedFilter } from "../../stores/orchestrationStore";
import { SectionTabs, sectionTab } from "../ui/SectionTabs";

interface FleetFeedListProps {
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
  selectedTaskId,
  filter,
  searchQuery,
  onSelectTask,
  onFilterChange,
  onSearchChange,
}: FleetFeedListProps) {
  const t = useT();
  const normalizedQuery = searchQuery.trim().toLowerCase();

  const filtered = tasks.filter((task) => {
    if (filter === "action" && !taskNeedsAction(task)) return false;
    if (filter === "running" && task.state !== "running" && task.state !== "ready") return false;
    if (filter === "done" && !taskIsSettled(task)) return false;
    if (!normalizedQuery) return true;
    return (
      task.title.toLowerCase().includes(normalizedQuery) ||
      task.id.toLowerCase().includes(normalizedQuery) ||
      task.agentId.toLowerCase().includes(normalizedQuery) ||
      task.branch.toLowerCase().includes(normalizedQuery)
    );
  });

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
    if (task.state === "completed") {
      return { label: t("orchestration.badgeDone"), icon: <CheckCircle2 className="size-3" />, tone: "text-[var(--taomni-success-text)]" };
    }
    if (task.state === "pending" || task.state === "blocked_dependency") {
      return { label: t("orchestration.badgeDependency"), icon: <Clock className="size-3" />, tone: "text-[var(--taomni-text-muted)]" };
    }
    return { label: t("orchestration.badgeWork"), icon: <Play className="size-3" />, tone: "text-[var(--taomni-success-text)]" };
  };

  return (
    <section
      data-testid="fleet-feed-list"
      className="flex h-full w-80 shrink-0 flex-col border-r border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)]"
    >
      <div className="border-b border-[var(--taomni-card-border)] p-3 space-y-2">
        <div className="relative flex items-center">
          <Search className="pointer-events-none absolute left-2.5 size-3.5 text-[var(--taomni-text-muted)]" />
          <input
            type="text"
            data-testid="fleet-feed-search"
            value={searchQuery}
            onChange={(e) => onSearchChange(e.target.value)}
            placeholder={t("orchestration.searchPlaceholder")}
            aria-label={t("orchestration.searchPlaceholder")}
            className="w-full rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] py-1.5 pl-8 pr-7 text-xs text-[var(--taomni-text)] focus:outline-none"
          />
          {searchQuery && (
            <button
              type="button"
              aria-label={t("orchestration.clearSearch")}
              onClick={() => onSearchChange("")}
              className="absolute right-2 text-[var(--taomni-text-muted)] hover:text-[var(--taomni-text)]"
            >
              <X className="size-3.5" />
            </button>
          )}
        </div>

        <SectionTabs className="flex gap-1" aria-label="Feed filters">
          {([
            { id: "all", label: t("orchestration.filterAll") },
            { id: "action", label: `${t("orchestration.filterAction")}${actionCount > 0 ? ` (${actionCount})` : ""}` },
            { id: "running", label: t("orchestration.filterRunning") },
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

      <div className="flex-1 overflow-y-auto p-2 space-y-1.5">
        {filtered.length === 0 ? (
          <p data-testid="fleet-feed-empty" className="p-4 text-center text-xs text-[var(--taomni-text-muted)]">
            {t("orchestration.emptyTasks")}
          </p>
        ) : (
          filtered.map((task) => {
            const badge = badgeFor(task);
            const selected = task.id === selectedTaskId;
            return (
              <button
                key={task.id}
                type="button"
                data-testid={`fleet-task-item-${task.id}`}
                data-selected={selected || undefined}
                onClick={() => onSelectTask(task.id)}
                className={`w-full rounded border p-2.5 text-left transition-colors ${
                  selected
                    ? "border-[var(--taomni-accent)] bg-[var(--taomni-bg)]"
                    : "border-[var(--taomni-card-border)] bg-transparent hover:bg-[var(--taomni-hover)]"
                }`}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="font-mono text-ui-small text-[var(--taomni-text-muted)]">{task.id}</span>
                  <span className={`inline-flex items-center gap-1 text-ui-small font-medium ${badge.tone}`}>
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
              </button>
            );
          })
        )}
      </div>
    </section>
  );
}
