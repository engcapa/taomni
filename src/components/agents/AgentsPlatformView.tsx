import { OwnerFileReviewScope } from "./OwnerFileReviewScope";
import { FleetStartupIssue } from "./FleetStartupIssue";
import { FleetAutomationModal } from "./FleetAutomationModal";
import { FleetDevelopmentProfiles } from "./FleetDevelopmentProfiles";
import { FleetNoteOwner } from "./FleetNoteOwner";
import { FleetNoteVersions } from "./FleetNoteVersions";
import { FleetPersonalMail } from "./FleetPersonalMail";
import { FleetTransfers } from "./FleetTransfers";
import { FleetCalculatorRates } from "./FleetCalculatorRates";
import { FleetModuleActivation } from "./FleetModuleActivation";
import { useEffect, useLayoutEffect, useState } from "react";
import { Bot, Coins, ListChecks, Plus, Radio, RefreshCw, Settings } from "lucide-react";
import { useT } from "../../lib/i18n";
import { orchestrationListenEvents } from "../../lib/orchestration/ipc";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { Button } from "../ui/Button";
import { IconButton } from "../ui/IconButton";
import { SectionTabs, sectionTab } from "../ui/SectionTabs";
import { FleetRunContext } from "./FleetRunContext";
import { revealRun, useFeedLifetime } from "./feedView";
import { FleetInbox } from "./FleetFeedList";
import { FleetNewRunModal } from "./FleetNewRunModal";
import { FleetModelArtifacts } from "./FleetModelArtifacts";
import { FleetSettingsModal } from "./FleetSettingsModal";
import { useDispatchGate } from "./useDispatchGate";
import { FleetTaskDetail } from "./FleetTaskDetail";
import { createWorktreeReviewOverlay, WorktreeReviewOverlay } from "./worktreeReviewOverlay";
import { FleetUsageView } from "./FleetUsageView";

/** Taomni Agent Platform — Fleet Feed & Usage Workbench (§9). */
export function AgentsPlatformView({ docked = false }: { docked?: boolean } = {}) {
  const t = useT();
  const store = useOrchestrationStore();
  useFeedLifetime();
  const showDetail = store.compactDetail;
  const [automationOpen, setAutomationOpen] = useState(false);
  // Match the actual Tailwind max-[701px]:hidden breakpoint. Wide detail
  // remains visible when compactDetail is false; do not revoke its review.
  const [compactReviewMedia] = useState(() => typeof window.matchMedia === "function"
    ? window.matchMedia("(width < 701px)") : null);
  const [worktreeOverlay] = useState(() => createWorktreeReviewOverlay(() =>
    (compactReviewMedia?.matches ?? window.innerWidth < 701) && !useOrchestrationStore.getState().compactDetail));
  useLayoutEffect(() => {
    const observe = worktreeOverlay.visibilityChanged;
    if (compactReviewMedia) compactReviewMedia.addEventListener("change", observe);
    else window.addEventListener("resize", observe);
    observe();
    return () => {
      if (compactReviewMedia) compactReviewMedia.removeEventListener("change", observe);
      else window.removeEventListener("resize", observe);
    };
  }, [compactReviewMedia, worktreeOverlay]);

  function changeAutomationOpen(open: boolean) {
    worktreeOverlay.setBlocked(open);
    setAutomationOpen(open);
  }

  const [warning, setWarning] = useState<{ generation: string; seq: string }>();
  useEffect(() => {
    if (!warning) return;
    if (!store.connected || store.windowLabel !== "main" || store.generation !== warning.generation) {
      setWarning(undefined);
      return;
    }
    const timeout = window.setTimeout(() => setWarning(undefined), 10_000);
    return () => window.clearTimeout(timeout);
  }, [warning, store.connected, store.windowLabel, store.generation]);

  useEffect(() => {
    void useOrchestrationStore.getState().init();
    let lastWarning: { generation: string; seq: bigint } | undefined;
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void orchestrationListenEvents((payload) => {
      if (disposed) return;
      const state = useOrchestrationStore.getState();
      // The event carries no account data. A refresh may already be in
      // progress for the preceding turn, so handle the warning before it.
      if (payload.eventType === "budget.warning_80" && !payload.resync && state.connected && state.subscriptionId &&
        state.windowLabel === "main" && payload.generation === state.generation && state.generation &&
        typeof payload.seq === "string" && /^[1-9]\d{0,18}$/.test(payload.seq)) {
        const seq = BigInt(payload.seq);
        if (seq > BigInt(state.watermarkSeq || "0") &&
          (lastWarning?.generation !== state.generation || seq > lastWarning.seq)) {
          lastWarning = { generation: state.generation, seq };
          setWarning({ generation: state.generation, seq: payload.seq });
        }
      }
      void state.syncEventsSince(payload);
    }).then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    });
    const onOnline = () => {
      const state = useOrchestrationStore.getState();
      if (state.capabilities.includes("run.plan") && !state.loading) {
        void state.syncEventsSince();
      }
    };
    window.addEventListener("online", onOnline);
    const onSelectEvent = (evt: Event) => {
      const detail = (evt as CustomEvent<{ taskId?: string; runId?: string }>).detail;
      const current = useOrchestrationStore.getState();
      const task = current.tasks.find((row) => detail?.taskId ? row.id === detail.taskId : row.runId === detail?.runId);
      if (task) {
        revealRun(task.runId);
        current.setSearchQuery("");
        current.setFilter("all");
        current.selectTask(task.id);
      }
    };
    const poll = window.setInterval(() => {
      const state = useOrchestrationStore.getState();
      if (state.capabilities.includes("run.plan") && !state.loading && !state.error && !document.hidden) void state.syncEventsSince();
    }, 4000);
    window.addEventListener("taomni:fleet-feed-select", onSelectEvent);
    return () => {
      disposed = true;
      unlisten?.();
      window.clearInterval(poll);
      window.removeEventListener("online", onOnline);
      void useOrchestrationStore.getState().dispose();
      window.removeEventListener("taomni:fleet-feed-select", onSelectEvent);
    };
  }, []);

  const selectedTask = store.tasks.find((item) => item.id === store.selectedTaskId);
  const gate = useDispatchGate(automationOpen ? undefined : selectedTask?.id);
  const selectedApprovals = selectedTask
    ? store.approvals.filter((a) => a.taskId === selectedTask.id && a.runId === selectedTask.runId && a.dispatchId === selectedTask.activeDispatchId)
      .sort((a, b) => Number(b.state === "open") - Number(a.state === "open") || b.createdAtMs - a.createdAtMs || a.id.localeCompare(b.id))
    : [];
  const selectedQuestion = selectedTask
    ? store.questions.filter(
        (q) => q.dispatchId === selectedTask.activeDispatchId && (!q.taskId || q.taskId === selectedTask.id),
      ).sort((a, b) => Number(b.status === "open") - Number(a.status === "open") || b.createdAtMs - a.createdAtMs)[0]
    : undefined;

  return (
    <div
      data-testid="agents-platform-view"
      className="flex h-full w-full min-h-0 flex-col bg-[var(--taomni-bg)] text-[var(--taomni-text)]"
    >
      <header className="flex flex-wrap items-center justify-between gap-3 border-b border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)] px-4 py-2.5">
        <div className="flex items-center gap-3">
          <div className="inline-flex items-center gap-2">
            <Bot className="size-4 text-[var(--taomni-accent)]" />
            <span className="text-sm font-semibold">{t("orchestration.title")}</span>
          </div>
          <SectionTabs className="flex items-center gap-1" aria-label={t("orchestration.title")}>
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

        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <span
            data-testid="fleet-runtime-health"
            className="inline-flex items-center gap-1.5 rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2.5 py-1 text-xs"
          >
            <Radio className={`size-3 ${store.connected ? "text-[var(--taomni-success-text)]" : "text-[var(--taomni-danger-text)]"}`} />
            <span>
              {store.generation.startsWith("browser-stub") && <span>{t("orchestration.sample")} · </span>}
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
            disabled={!store.connected || !store.subscriptionId}
            onClick={() => store.setNewRunOpen(true)}
            className="inline-flex items-center gap-1 px-2.5 py-1 text-xs"
          >
            <Plus className="size-3.5" />
            {t("orchestration.newRun")}
          </Button>

          {store.windowLabel === "main" && <Button data-testid="fleet-automation-open" disabled={!store.connected} onClick={() => changeAutomationOpen(true)}>{t("orchestration.automationTitle")}</Button>}

          <FleetPersonalMail />
          <FleetNoteOwner />
          <FleetNoteVersions />
          <FleetDevelopmentProfiles />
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
            disabled={!store.connected}
            onClick={() => store.setSettingsOpen(true)}
            className="taomni-btn px-1.5 py-1"
          >
            <Settings className="size-3.5" />
          </IconButton>
        </div>
      </header>
      {warning && store.connected && store.windowLabel === "main" && warning.generation === store.generation && (
        <p role="status" data-testid="fleet-budget-live-warning"
          className="bg-[var(--taomni-warning-bg)] px-4 py-2 text-xs text-[var(--taomni-warning-text)]">
          {t("orchestration.budgetWarningLive")}
        </p>
      )}
      {!store.settingsOpen && store.generation && <FleetModelArtifacts generation={store.generation} activity />}
      <FleetTransfers />
      {store.page === "feed" && !store.settingsOpen && !store.newRunOpen && !automationOpen && <FleetCalculatorRates />}
      {store.page === "feed" && !store.settingsOpen && !store.newRunOpen && !automationOpen && <FleetModuleActivation />}

      {store.error && (
        <div
          role="alert"
          data-testid="fleet-error-banner"
          className="flex max-h-[40vh] items-start justify-between gap-2 overflow-y-auto border-b border-[var(--taomni-danger-border)] bg-[var(--taomni-danger-bg)] px-4 py-1.5 text-xs text-[var(--taomni-danger-text)]"
        >
          <div className="min-w-0 break-words"><FleetStartupIssue error={store.error} /> {store.syncedAt && !store.connected && t("orchestration.lastSync", {
            time: new Date(store.syncedAt).toLocaleTimeString(), seq: store.watermarkSeq,
          })}</div>
          <Button data-testid="fleet-reconnect" onClick={() => void store.refresh()} className="shrink-0 px-2 py-0.5 text-xs">
            {t("orchestration.reconnect")}
          </Button>
        </div>
      )}

      {store.page === "feed" && showDetail && (
        <div className="min-[701px]:hidden">
          <Button data-testid="fleet-back-to-list" onClick={() => useOrchestrationStore.setState({ compactDetail: false })}>{t("orchestration.backToList")}</Button>
        </div>
      )}
      <div className="relative flex flex-1 min-h-0 min-w-0 overflow-hidden pb-11">
        {store.page === "feed" ? (
          <>
            {!docked && (
              <div className={showDetail ? "max-[701px]:hidden" : "max-[701px]:w-full"}>
                <FleetInbox />
              </div>
            )}
            <div className={`flex flex-1 min-w-0 ${showDetail ? "" : "max-[701px]:hidden"}`}>
            <WorktreeReviewOverlay.Provider value={worktreeOverlay}>
            <FleetTaskDetail
              key={JSON.stringify([store.generation, selectedTask?.id, selectedTask?.activeDispatchId])}
              task={selectedTask}
              dispatchGate={gate}
              approvals={selectedApprovals}
              question={selectedQuestion}
              annotations={store.annotations}
              reconciled={selectedTask ? !selectedTask.operationId && store.reconciledTaskIds.includes(selectedTask.id) : false}
              onDecideApproval={store.decideApproval}
              onAnswerQuestion={store.answerQuestion}
              onReconcileUnknown={store.reconcileUnknownEffect}
              onStopTask={store.stopTask}
              onRetryTask={store.retryTask}
              onAddAnnotation={store.addDiffAnnotation}
              onSendAnnotations={store.sendDraftAnnotations}
              onResolveAnnotation={store.resolveAnnotation}
            />
            </WorktreeReviewOverlay.Provider>
            </div>
            <FleetRunContext />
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

      {automationOpen && <FleetAutomationModal onClose={() => changeAutomationOpen(false)} />}

      <OwnerFileReviewScope>
        {store.settingsOpen && (
          <FleetSettingsModal
            maxConcurrentSlots={store.maxConcurrentSlots}
            onClose={() => store.setSettingsOpen(false)}
            onSave={store.updateMaxSlots}
          />
        )}
      </OwnerFileReviewScope>
    </div>
  );
}
