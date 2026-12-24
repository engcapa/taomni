import { useEffect } from "react";
import { Bot, Coins, ListChecks, Plus, Radio, RefreshCw, Settings } from "lucide-react";
import { useT } from "../../lib/i18n";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { Button } from "../ui/Button";
import { IconButton } from "../ui/IconButton";
import { SectionTabs, sectionTab } from "../ui/SectionTabs";
import { FleetFeedList } from "./FleetFeedList";
import { FleetNewRunModal } from "./FleetNewRunModal";
import { FleetSettingsModal } from "./FleetSettingsModal";
import { FleetTaskDetail } from "./FleetTaskDetail";
import { FleetUsageView } from "./FleetUsageView";

/** Taomni Agent Platform — Fleet Feed & Usage Workbench (§9). */
export function AgentsPlatformView() {
  const t = useT();
  const store = useOrchestrationStore();

  useEffect(() => {
    void useOrchestrationStore.getState().init();
    const onSelectEvent = (evt: Event) => {
      const detail = (evt as CustomEvent<{ taskId?: string }>).detail;
      if (detail?.taskId) {
        useOrchestrationStore.getState().selectTask(detail.taskId);
      }
    };
    window.addEventListener("taomni:fleet-feed-select", onSelectEvent);
    return () => {
      window.removeEventListener("taomni:fleet-feed-select", onSelectEvent);
    };
  }, []);

  const selectedTask = store.tasks.find((item) => item.id === store.selectedTaskId);
  const selectedApproval = selectedTask
    ? store.approvals.find((a) => a.taskId === selectedTask.id)
    : undefined;
  const selectedQuestion = selectedTask
    ? store.questions.find(
        (q) => q.taskId === selectedTask.id || q.dispatchId === selectedTask.activeDispatchId,
      )
    : undefined;

  return (
    <div
      data-testid="agents-platform-view"
      className="flex h-full w-full min-h-0 flex-col bg-[var(--taomni-bg)] text-[var(--taomni-text)]"
    >
      <header className="flex items-center justify-between gap-3 border-b border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)] px-4 py-2.5">
        <div className="flex items-center gap-3">
          <div className="inline-flex items-center gap-2">
            <Bot className="size-4 text-[var(--taomni-accent)]" />
            <span className="text-sm font-semibold">{t("orchestration.title")}</span>
          </div>
          <SectionTabs className="flex items-center gap-1" aria-label="Fleet workspace views">
            <button
              type="button"
              data-testid="fleet-tab-feed"
              {...sectionTab(store.page === "feed")}
              onClick={() => store.setPage("feed")}
              className={`inline-flex items-center gap-1.5 rounded px-2.5 py-1 text-xs ${
                store.page === "feed"
                  ? "bg-[var(--taomni-accent)] text-white font-medium"
                  : "text-[var(--taomni-text-muted)] hover:bg-[var(--taomni-hover)]"
              }`}
            >
              <ListChecks className="size-3.5" />
              {t("orchestration.feedTab")}
            </button>
            <button
              type="button"
              data-testid="fleet-tab-usage"
              {...sectionTab(store.page === "usage")}
              onClick={() => store.setPage("usage")}
              className={`inline-flex items-center gap-1.5 rounded px-2.5 py-1 text-xs ${
                store.page === "usage"
                  ? "bg-[var(--taomni-accent)] text-white font-medium"
                  : "text-[var(--taomni-text-muted)] hover:bg-[var(--taomni-hover)]"
              }`}
            >
              <Coins className="size-3.5" />
              {t("orchestration.usageTab")}
            </button>
          </SectionTabs>
        </div>

        <div className="flex items-center gap-2">
          <span
            data-testid="fleet-runtime-health"
            className="inline-flex items-center gap-1.5 rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2.5 py-1 text-xs"
          >
            <Radio className={`size-3 ${store.connected ? "text-[var(--taomni-success-text)]" : "text-[var(--taomni-danger-text)]"}`} />
            <span>
              {store.connected ? t("orchestration.connected") : t("orchestration.disconnected")}
            </span>
            <span className="text-[var(--taomni-text-muted)]">·</span>
            <span className="font-mono text-[var(--taomni-text-muted)]">
              {t("orchestration.slotsLabel", {
                active: store.activeSlots,
                limit: store.maxConcurrentSlots,
              })}
            </span>
          </span>

          <Button
            variant="primary"
            data-testid="agents-dispatch-open"
            onClick={() => store.setNewRunOpen(true)}
            className="inline-flex items-center gap-1 px-2.5 py-1 text-xs"
          >
            <Plus className="size-3.5" />
            {t("orchestration.newRun")}
          </Button>

          <IconButton
            label={t("orchestration.refresh")}
            data-testid="fleet-refresh-btn"
            onClick={() => void store.refresh()}
            className="taomni-btn px-1.5 py-1"
          >
            <RefreshCw className={`size-3.5 ${store.loading ? "animate-spin" : ""}`} />
          </IconButton>

          <IconButton
            label={t("orchestration.settings")}
            data-testid="fleet-settings-btn"
            onClick={() => store.setSettingsOpen(true)}
            className="taomni-btn px-1.5 py-1"
          >
            <Settings className="size-3.5" />
          </IconButton>
        </div>
      </header>

      {store.error && (
        <div
          role="alert"
          data-testid="fleet-error-banner"
          className="flex items-center justify-between border-b border-[var(--taomni-danger-border)] bg-[var(--taomni-danger-bg)] px-4 py-1.5 text-xs text-[var(--taomni-danger-text)]"
        >
          <span>{store.error}</span>
          <Button onClick={() => void store.refresh()} className="px-2 py-0.5 text-xs">
            {t("orchestration.reconnect")}
          </Button>
        </div>
      )}

      <div className="flex flex-1 min-h-0 overflow-hidden">
        {store.page === "feed" ? (
          <>
            <FleetFeedList
              tasks={store.tasks}
              selectedTaskId={store.selectedTaskId}
              filter={store.filter}
              searchQuery={store.searchQuery}
              onSelectTask={store.selectTask}
              onFilterChange={store.setFilter}
              onSearchChange={store.setSearchQuery}
            />
            <FleetTaskDetail
              task={selectedTask}
              approval={selectedApproval}
              question={selectedQuestion}
              annotations={store.annotations}
              handoffConfirmed={selectedTask ? store.handoffConfirmedIds.includes(selectedTask.id) : false}
              reconciled={selectedTask ? store.reconciledTaskIds.includes(selectedTask.id) : false}
              onDecideApproval={store.decideApproval}
              onAnswerQuestion={store.answerQuestion}
              onConfirmHandoff={store.confirmHandoff}
              onReconcileUnknown={store.reconcileUnknownEffect}
              onStopTask={store.stopTask}
              onRetryTask={store.retryTask}
              onAddAnnotation={store.addDiffAnnotation}
              onSendAnnotations={store.sendDraftAnnotations}
              onResolveAnnotation={store.resolveAnnotation}
            />
          </>
        ) : (
          <FleetUsageView tasks={store.tasks} />
        )}
      </div>

      {store.newRunOpen && (
        <FleetNewRunModal
          onClose={() => store.setNewRunOpen(false)}
          onSubmit={store.createRunWithTasks}
        />
      )}

      {store.settingsOpen && (
        <FleetSettingsModal
          maxConcurrentSlots={store.maxConcurrentSlots}
          onClose={() => store.setSettingsOpen(false)}
          onSave={store.updateMaxSlots}
        />
      )}
    </div>
  );
}
