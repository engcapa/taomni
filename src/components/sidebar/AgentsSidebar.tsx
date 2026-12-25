import { FleetInbox } from "../agents/FleetFeedList";
import { Bot, Plus } from "lucide-react";
import { useT } from "../../lib/i18n";
import { openFleetFeed } from "../../lib/orchestration/ipc";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { Button } from "../ui/Button";

export function AgentsSidebar() {
  const t = useT();
  const connected = useOrchestrationStore((s) => s.connected);
  const feed = useOrchestrationStore((s) => s.page === "feed");
  const runs = useOrchestrationStore((s) => s.runs);
  const setNewRunOpen = useOrchestrationStore((s) => s.setNewRunOpen);

  return (
    <div data-testid="agents-sidebar" className="flex h-full flex-col gap-3 p-3 text-xs">
      <div className="flex items-center justify-between gap-2">
        <span className="font-semibold text-[var(--taomni-text)] inline-flex items-center gap-1.5">
          <Bot className="size-4 text-[var(--taomni-accent)]" />
          {t("orchestration.title")}
        </span>
        <Button
          variant="default"
          disabled={!connected}
          data-testid="agents-sidebar-new-run"
          onClick={() => {
            openFleetFeed();
            setNewRunOpen(true);
          }}
          className="inline-flex items-center gap-1 px-2 py-0.5 text-xs"
        >
          <Plus className="size-3" />
          {t("orchestration.newRun")}
        </Button>
      </div>

      {feed ? <div className="-mx-3 min-h-0 flex-1"><FleetInbox docked /></div> : <div className="space-y-1.5 overflow-y-auto">
        <div className="text-ui-small font-medium text-[var(--taomni-text-muted)]">
          {t("orchestration.runsSection")}
        </div>
        {runs.length === 0 ? (
          <button
            type="button"
            onClick={() => openFleetFeed()}
            className="w-full rounded border border-[var(--taomni-card-border)] px-2.5 py-2 text-left text-[var(--taomni-text-muted)] hover:bg-[var(--taomni-hover)]"
          >
            {t("orchestration.sidebarOpenFeed")}
          </button>
        ) : (
          runs.map((run) => (
            <button
              key={run.id}
              type="button"
              onClick={() => openFleetFeed({ runId: run.id })}
              className="w-full rounded border border-[var(--taomni-card-border)] p-2 text-left hover:bg-[var(--taomni-hover)]"
            >
              <div className="font-medium text-[var(--taomni-text)] truncate">{run.projectId}</div>
              <div className="text-ui-small text-[var(--taomni-text-muted)] truncate">{run.objective}</div>
            </button>
          ))
        )}
      </div>}
    </div>
  );
}
