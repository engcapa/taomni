import { remoteTaskOwner } from "../../stores/remoteSessionOwner";
import { useObservedOwner } from "./useObservedOwner";
import { deepSeekAgent } from "../../lib/orchestration/deepSeekReview";
import { FleetHandoff } from "./FleetHandoff";
import { FleetWorktreeRecovery } from "./FleetWorktreeRecovery";
import { useWorktreeInput } from "./FleetWorktreeInput";
import { useAcpDocument } from "./FleetAcpDocument";
import { peerDescription, textApproval, workspaceAvailable, workspacePeer } from "../../lib/orchestration/acpPeer";
import { acpPlanKey, acpPlanOwner } from "../../stores/acpPlanApproval";
import { canApproveLocal, debugSeries, debugStep, localAction, localApprovals } from "../../lib/orchestration/localPlan";
import { FleetLocalAction } from "./FleetLocalAction";
import { databaseTask, databaseOptions, selectedDatabase, remoteSessionAction } from "../../lib/orchestration/databaseSession";
import { useSshTreeContinuity } from "./useSshTreeContinuity";
import { FleetDatabaseSession } from "./FleetDatabaseSession";
import { FleetTaskNotice } from "./FleetTaskNotice";
import { FleetTaskReference } from "./FleetTaskReference";
import { FleetSqliteReceipts } from "./FleetSqliteReceipts";
import { useBranchApproval } from "./FleetBranchPlan";
import { useDelegateReview } from "./FleetDelegatePlan";
import { blockedPlanPreset } from "../../lib/orchestration/planPreset";
import { canReviewModel } from "../../lib/orchestration/modelReview";
import { useEffect, useState, type KeyboardEvent, type ReactNode } from "react";
import {
  AlertTriangle,
  GitBranch,
  HelpCircle,
  RotateCcw,
  Square,
} from "lucide-react";
import { FleetDocumentHistory } from "./FleetDocumentHistory";
import { FleetArtifactRetirement } from "./FleetArtifactRetirement";
import { FleetUndoExpiry } from "./FleetUndoExpiry";
import { FleetRetention } from "./FleetRetention";
import { FleetContinueRun } from "./FleetContinueRun";
import { useT } from "../../lib/i18n";
import type {
  OrchestrationApproval,
  OrchestrationQuestion,
  OrchestrationTask,
} from "../../lib/orchestration/ipc";
import { useOrchestrationStore, type DiffAnnotation } from "../../stores/orchestrationStore";
import { SectionTabs, sectionTab } from "../ui/SectionTabs";
import { FleetAcpResident } from "./FleetAcpResident";
import { FleetAcpInterrupt, FleetAcpRecovery } from "./FleetAcpInterrupt";
import { FleetSubCoordinator } from "./FleetSubCoordinator";
import { FleetAcpOutput } from "./FleetAcpOutput";
import { FleetAcpBackground } from "./FleetAcpBackground";
import { useVaultStore } from "../../stores/vaultStore";
import { terminalTask } from "../../stores/ptyOwner";
import { usePtyOwner } from "./usePtyOwner";
import { FleetPtyReview } from "./FleetPtyReview";
import { FleetPtyInterruptedExit } from "./FleetPtyInterruptedExit";
import { FleetModelReview } from "./FleetModelReview";
import { useModelPlanApproval } from "./FleetModelPlanApproval";
import { FleetGeminiPlan } from "./FleetGeminiPlan";
import { FleetApproval, useDeadline, useFleetTickets } from "./FleetApproval";
import { FleetRunTools } from "./FleetRunTools";
import { FleetDiffReview } from "./FleetDiffReview";
import { capturedDiffRange, initialDiffSelection, type DiffSide } from "../../lib/orchestration/diffAnnotation";
import { Button } from "../ui/Button";

function submitChord(e: KeyboardEvent<HTMLTextAreaElement>, submit: () => void) {
  const mac = /Mac/.test(navigator.platform);
  if (e.key !== "Enter" || e.repeat || e.shiftKey || e.altKey || e.nativeEvent.isComposing ||
      e.nativeEvent.keyCode === 229 || !(mac ? e.metaKey : e.ctrlKey)) return;
  e.preventDefault();
  submit();
}

interface FleetTaskDetailProps {
  dispatchGate?: ReactNode;
  task: OrchestrationTask | undefined;
  approvals: OrchestrationApproval[];
  question: OrchestrationQuestion | undefined;
  annotations: DiffAnnotation[];
  reconciled: boolean;
  onDecideApproval: (approval: OrchestrationApproval, decision: "allow" | "deny") => Promise<boolean>;
  onAnswerQuestion: (question: OrchestrationQuestion, body: string) => Promise<boolean>;
  onReconcileUnknown: (taskId: string, confirmed: boolean) => Promise<void>;
  onStopTask: (taskId: string) => Promise<void>;
  onRetryTask: (taskId: string) => Promise<void>;
  onAddAnnotation: (taskId: string, filePath: string, startLine: number, endLine: number, body: string, side?: DiffSide) => boolean | Promise<boolean>;
  onSendAnnotations: (taskId: string) => void;
  onResolveAnnotation: (annotationId: string) => void;
}

export function FleetTaskDetail({
  task,
  dispatchGate,
  approvals,
  question,
  annotations,
  reconciled,
  onDecideApproval,
  onAnswerQuestion,
  onReconcileUnknown,
  onStopTask,
  onRetryTask,
  onAddAnnotation,
  onSendAnnotations,
  onResolveAnnotation,
}: FleetTaskDetailProps) {
  const t = useT();
  const { approval, index, total, select } = useFleetTickets(approvals);
  const [redisTarget, setRedisTarget] = useState<string | null>(null);
  const [sqliteTarget, setSqliteTarget] = useState<string | null>(null);
  const [docxTarget, setDocxTarget] = useState<string | null>(null);
  const [documentTarget, setDocumentTarget] = useState<string | null>(null);
  const [jobTarget, setJobTarget] = useState<string | null>(null);
  const [dbTarget, setDbTarget] = useState<string | null>(null);
  const [ptyTarget, setPtyTarget] = useState<string | null>(null);
  const [directoryTarget, setDirectoryTarget] = useState<string | null>(null);
  const [fileStatTarget, setFileStatTarget] = useState<string | null>(null);
  const [editTask, setEditTask] = useState<string | null>(null);
  const [changesOnly, setChangesOnly] = useState(false);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const delegation = useDelegateReview(task, !!busyAction);
  const [toolTarget, setToolTarget] = useState("");
  const hasTools = useOrchestrationStore((s) => s.capabilities.includes("run.tools"));
  const generation = useOrchestrationStore((s) => s.generation);
  const connected = useOrchestrationStore((s) => s.connected);
  const discard = useOrchestrationStore((s) => s.discardAnnotation);
  const markReviewViewed = useOrchestrationStore((s) => s.markReviewViewed);
  const approvePlan = useOrchestrationStore((s) => s.approvePlan);
  const run = useOrchestrationStore((s) => s.runs.find((row) => row.id === task?.runId));
  const presetIssue = useOrchestrationStore((s) => task?.planOnly && run && run.leadAgent !== "Taomni Built-in"
    ? blockedPlanPreset(s, run.id) : undefined);
  const branches = useBranchApproval(task, run, !!busyAction);
  const frozen = run?.state === "frozen";
  const archived = run?.state === "archived";
  const retirement = useOrchestrationStore((s) => s.capabilities.includes("artifact.retirement"));
  const recovery = useOrchestrationStore((s) => s.capabilities.includes("worktree.recovery"));
  const expiry = useOrchestrationStore((s) => s.capabilities.includes("document.expiry"));
  const readOnly = frozen || archived;
  useEffect(() => { if (readOnly) setToolTarget(""); }, [readOnly]);
  const canMutateCurrentRun = () => {
    const current = useOrchestrationStore.getState();
    return current.connected && current.generation === generation &&
      current.runs.some((row) => row.id === task?.runId && row.state !== "frozen" && row.state !== "archived");
  };
  const questionExpired = useDeadline(question?.deadlineAtMs);
  const canAnswer = !readOnly && question?.status === "open" && !questionExpired &&
    (!question.allowedResponders.length || question.allowedResponders.includes("human"));
  const label = useOrchestrationStore((s) => s.windowLabel);
  const redisPlan = label === "main" && task?.requestedScope?.includes("redis.info_readonly")
    ? JSON.stringify([generation, task.runId, task.id, task.revision]) : null;
  const sqlitePlan = label === "main" && task?.requestedScope?.includes("db.describe_table")
    ? JSON.stringify([generation, task.runId, task.id, task.revision]) : null;
  const docxPlan = label === "main" && task?.requestedScope?.includes("viewer.read_docx")
    ? JSON.stringify([generation, task.runId, task.id, task.revision]) : null;
  const proposals = useOrchestrationStore((s) => s.capabilities.includes("document.proposals"));
  const documentPlan = proposals && label === "main" && task?.requestedScope?.includes("document.edit")
    ? JSON.stringify([generation, task.runId, task.id, task.revision]) : null;
  const epoch = useVaultStore((s) => s.securityEpoch);
  const locked = useVaultStore((s) => s.state === "locked" || s.requiresUnlock || s.transitionPending);
  const textPeer = useOrchestrationStore((s) =>
    textApproval(task, workspaceAvailable(s.acpV2Peer, s.capabilities) ? s.acpV2Peer : null));
  const textInvalid = useOrchestrationStore((s) => s.error === "orch.error.acpUnsynchronized");
  const textOwner = useObservedOwner(textPeer !== undefined ? task?.id : undefined, acpPlanOwner);
  const textReceipt = useOrchestrationStore((s) => textPeer !== undefined && task
    ? s.acpPlanChecks[acpPlanKey(s.generation, task.runId)] : undefined);
  const textCheck = textReceipt?.status;
  const textPending = textPeer !== undefined && (!textPeer || !textOwner.binding || !!textCheck);
  const textNotice = !textPeer ? "orchestration.acpPeerChanged"
    : textReceipt && textReceipt.taskId !== task?.id ? "orchestration.acpPlanUnavailable"
    : textInvalid && textCheck === "unknown" ? "orchestration.acpPlanUnknown"
    : !textOwner.binding ? "orchestration.acpPlanUnavailable"
    : textCheck === "pending" ? "orchestration.acpPlanSending"
    : textCheck === "received" ? "orchestration.acpPlanReceived" : "orchestration.acpPlanUnknown";
  const sample = useWorktreeInput(task?.id, editTask === task?.id, !!busyAction);
  const attachment = useAcpDocument(task, run?.projectId,
    !textPending || textCheck === "pending" ? textPeer?.peerRef : undefined, !!busyAction || !!textCheck);
  const database = selectedDatabase(task?.requestedScope);
  const treeContinuity = useSshTreeContinuity(task, generation, epoch);
  const dbAllowed = useOrchestrationStore((s) => databaseTask(task, s.capabilities));
  const dbFailed = useOrchestrationStore((s) => s.error === "orch.error.sessionReadUnavailable");
  const job = localAction(task?.requestedScope);
  const jobAllowed = useOrchestrationStore((s) => !!task && !!job && canApproveLocal(task, s.capabilities, job));
  const stepsEnabled = useOrchestrationStore((s) => s.capabilities.includes(debugSeries));
  const stepsAllowed = stepsEnabled && job === debugStep;
  const headerEnabled = useOrchestrationStore((s) => s.capabilities.includes("lsp.publicHeader"));
  const headerAllowed = headerEnabled && (job === "lsp.definition" || job === "lsp.references");
  const headersEnabled = useOrchestrationStore((s) => s.capabilities.includes("lsp.publicHeaders"));
  const headersAllowed = headersEnabled && (job === "lsp.definition" || job === "lsp.references");
  const renameEnabled = useOrchestrationStore((s) => s.capabilities.includes("lsp.publicRename"));
  const renameAllowed = renameEnabled && job === "lsp.rename";
  const jobPlan = connected && task && jobAllowed && label === "main" && !locked && !dbFailed
    ? JSON.stringify([generation, epoch, task.runId, task.id, task.revision, task.agentId, job, headerAllowed, headersAllowed, stepsAllowed, renameAllowed]) : null;
  const jobPending = job && (!jobPlan || jobPlan !== jobTarget);
  useEffect(() => { setJobTarget(null); }, [jobPlan]);
  const remoteOwner = useObservedOwner(remoteSessionAction(database) && task?.planOnly ? task.id : undefined, remoteTaskOwner);
  const ownerReady = !remoteSessionAction(database) || !!remoteOwner.binding;
  const dbPlan = connected && task && dbAllowed && label === "main" && !locked && !dbFailed && ownerReady
    ? JSON.stringify([generation, epoch, task.runId, task.id, task.revision, task.agentId, database, remoteOwner.binding]) : null;
  const [unconfirmedRemote, setUnconfirmedRemote] = useState<string | null>(null);
  const remoteFailed = remoteSessionAction(database) && !!dbPlan && unconfirmedRemote === dbPlan;
  const dbPending = database && (remoteFailed || !dbPlan || dbPlan !== dbTarget);
  useEffect(() => { setDbTarget(null); }, [dbPlan]);
  const ptyPreset = useOrchestrationStore((s) => s.ptyPresets.find((p) => "pty:" + p.id === task?.agentId));
  const terminal = terminalTask(task);
  const terminalOwner = usePtyOwner(terminal ? task?.id : undefined, "task");
  const ptyPlan = terminalOwner.binding;
  const needsPtyReview = terminal && (!ptyPlan || ptyTarget !== ptyPlan);
  const hasBroker = useOrchestrationStore((s) => canReviewModel(task?.agentId, s.capabilities));
  const requestsModel = task?.requestedScope?.includes("model.request");
  const apiOwner = useOrchestrationStore((s) => task?.agentId === deepSeekAgent ? s.subscriptionId : undefined);
  const unlockedForModel = useVaultStore((s) => task?.agentId !== deepSeekAgent || (s.state === "unlocked" && !!apiOwner));
  const modelReview = connected && !locked && unlockedForModel && hasBroker && label === "main" && requestsModel;
  const modelPlan = useModelPlanApproval(task, !!busyAction);
  const directoryUnverified = useOrchestrationStore((s) => s.error === "orch.error.directoryReceiptMissing");
  const canList = useOrchestrationStore((s) => s.capabilities.includes("fs.list"));
  const directoryPlan = !directoryUnverified && !locked && connected && canList && label === "main" && task?.requestedScope?.includes("fs.list")
    && task.requestedScope.includes("worktree:read") && task.planOnly
    ? JSON.stringify([generation, epoch, task.runId, task.id, task.revision, task.agentId, task.requestedScope]) : null;
  useEffect(() => { if (!directoryPlan) setDirectoryTarget(null); }, [directoryPlan]);
  const fileStatPlan = label === "main" && task?.requestedScope?.includes("fs.stat")
    ? JSON.stringify([generation, task.runId, task.id, task.revision]) : null;
  const draftKey = JSON.stringify([task?.id, task?.activeDispatchId, task?.review?.id]);
  const answerKey = JSON.stringify([task?.id, question?.dispatchId, question?.id, question?.revision]);
  const draft = useOrchestrationStore((s) => s.drafts[draftKey]);
  const answerText = useOrchestrationStore((s) => s.drafts[answerKey]?.text ?? "");
  const first = initialDiffSelection(task?.review);
  const firstLine = first?.line ?? 1;
  const { text: noteText = "", start: selStart = firstLine, end: selEnd = firstLine } = draft ?? {};
  const selSide = draft ? draft.side ?? "modified" : first?.side ?? "modified";
  const validRange = !!task?.review && capturedDiffRange(task.review, selSide, selStart, selEnd);
  const write = (key: string, text: string, start = 1, end = start, side?: DiffSide) => {
    if (useOrchestrationStore.getState().generation !== generation) return;
    useOrchestrationStore.setState((s) => ({ drafts: { ...s.drafts, [key]: { text, start, end, ...(side ? { side } : {}) } } }));
  };
  const setAnswerText = (value: string) => write(answerKey, value);
  const setNoteText = (value: string) => write(draftKey, value, selStart, selEnd, selSide);

  if (!task) {
    return (
      <div data-testid="fleet-detail-empty" className="flex flex-1 items-center justify-center p-8 text-xs text-[var(--taomni-text-muted)]">
        {t("orchestration.selectTaskHint")}
      </div>
    );
  }

  const allTaskAnnotations = annotations.filter((a) => a.taskId === task.id);
  const taskAnnotations = allTaskAnnotations.filter((a) => a.snapshotId === task.review?.id);
  const canStop = !archived && task.dispatchState !== "stopping" && task.dispatchState !== "fenced" && (task.state === "running" || task.state === "waiting_input");
  const planCancelled = task.failureReason === "PLAN_CANCELLED_UNAPPROVED";
  const pendingPlan = task.planOnly && (task.agentId !== "Taomni Built-in" || !task.attemptCount);
  const canRetry = (run?.state === "active" || run?.state === "settled") && !task.retryBlocked && !planCancelled && !pendingPlan && task.failureReason !== "EFFECT_UNKNOWN" && task.uiKind !== "unknown" &&
    (task.state === "failed" || task.state === "circuit_broken" || task.state === "cancelled");

  const handleApproval = async (decision: "allow" | "deny") => {
    if (!canMutateCurrentRun() || !approval || busyAction || approval.ownerLabel !== label) return;
    setBusyAction(decision);
    try {
      await onDecideApproval(approval, decision);
    } finally {
      setBusyAction(null);
    }
  };

  const handleAnswer = async () => {
    if (!canMutateCurrentRun() || !canAnswer || !question || busyAction || !answerText.trim()) return;
    setBusyAction("answer");
    try {
      const ok = await onAnswerQuestion(question, answerText);
      if (ok && useOrchestrationStore.getState().drafts[answerKey]?.text === answerText) setAnswerText("");
    } finally {
      setBusyAction(null);
    }
  };

  const handleSelectLine = (lineNum: number, shiftKey: boolean, side: DiffSide) => {
    if (!readOnly) write(draftKey, noteText, shiftKey && side === selSide ? selStart : lineNum, lineNum, side);
  };

  const handleAddNote = () => {
    if (!canMutateCurrentRun() || !noteText.trim() || !task.review || busyAction || !validRange) return;
    const result = onAddAnnotation(task.id, task.review.path, selStart, selEnd, noteText,
      task.review.path === "plan.json" ? undefined : selSide);
    if (typeof result === "boolean") {
      if (result) setNoteText("");
      return;
    }
    setBusyAction("note");
    void result.then((ok) => {
      const current = useOrchestrationStore.getState().drafts[draftKey];
      if (ok && current?.text === noteText && current.start === selStart && current.end === selEnd
        && (current.side ?? "modified") === selSide) setNoteText("");
    }).finally(() => setBusyAction(null));
  };

  const rangeMin = Math.min(selStart, selEnd);
  const rangeMax = Math.max(selStart, selEnd);

  return (
    <div data-testid="fleet-task-detail" className="min-w-0 flex-1 space-y-4 overflow-y-auto break-words p-5">
      <div className="flex items-start justify-between gap-4 border-b border-[var(--taomni-card-border)] pb-3">
        <div className="space-y-1 min-w-0">
          <div className="flex flex-wrap items-center gap-2 text-xs text-[var(--taomni-text-muted)]">
            <span>{run?.projectId}</span>
            <span className="break-all font-mono">{task.id}</span>
            {!readOnly && !locked && label === "main" && <FleetTaskReference task={task} />}
            <span>·</span>
            <span>{task.agentId}</span>
            <span>·</span>
            <span className="inline-flex min-w-0 items-center gap-1 break-all font-mono">
              <GitBranch className="size-3" />
              {task.branch}
            </span>
          </div>
          <h2 className="text-base font-semibold text-[var(--taomni-text)]">{task.title}</h2>
          <div className="flex flex-wrap gap-3 text-xs text-[var(--taomni-text-muted)]">
            <span className="rounded bg-[var(--taomni-hover)] px-2 text-[var(--taomni-accent)]">{run?.policyVersion}</span>
            <span>{task.attemptCount ? t("orchestration.attempt", { count: task.attemptCount }) : t("orchestration.noGrant")}</span>
            {task.slotHeld != null && <span>{t(task.slotHeld ? "orchestration.slotHeld" : "orchestration.slotFree")}</span>}
          </div>
          {connected && !readOnly && <FleetAcpRecovery task={task} />}
          {connected && !readOnly && !locked && label === "main" && run &&
            <FleetAcpResident task={task} generation={generation} />}
          {connected && !readOnly && !locked && label === "main" && run && task.failureReason === "PTY_REVIEW_INTERRUPTED" &&
            <FleetPtyInterruptedExit task={task} generation={generation} />}
          {connected && !readOnly && (!task.acpRecovery || task.acpRecovery === "reconnected") && <FleetAcpBackground task={task} />}
          {connected && !readOnly && <FleetAcpInterrupt task={task} />}
          {(task.summary || task.progressNote) && <p className="text-xs text-[var(--taomni-text-muted)]">{task.summary || task.progressNote}</p>}
        </div>
        <div className="flex shrink-0 items-center gap-1.5">
          {hasTools && label === "main" && run && !readOnly && <>
            <Button disabled={!connected} data-testid="fleet-run-tools"
              onClick={() => { if (canMutateCurrentRun()) setToolTarget(JSON.stringify([generation, run.id, task.id])); }}>
              {t("orchestration.runTools")}
            </Button>
            {toolTarget === JSON.stringify([generation, run.id, task.id]) &&
              <FleetRunTools run={run} task={task} onClose={() => setToolTarget("")} />}
          </>}
          {canStop && (
            <Button
              disabled={!connected}
              data-testid="fleet-task-stop"
              onClick={() => void onStopTask(task.id)}
              className="inline-flex items-center gap-1 px-2.5 py-1 text-xs"
            >
              <Square className="size-3" />
              {t("orchestration.actionStop")}
            </Button>
          )}
          {canRetry && (
            <Button
              disabled={!connected}
              data-testid="fleet-task-retry"
              onClick={() => {
                const current = useOrchestrationStore.getState().tasks.find((row) => row.id === task.id);
                if (canMutateCurrentRun() && current && current.revision === task.revision && !current.retryBlocked &&
                    current.failureReason !== "PLAN_CANCELLED_UNAPPROVED") void onRetryTask(task.id);
              }}
              className="inline-flex items-center gap-1 px-2.5 py-1 text-xs"
            >
              <RotateCcw className="size-3" />
              {t(run?.state === "settled" ? "orchestration.actionReopenRetry" : "orchestration.actionRetry")}
            </Button>
          )}
        </div>
      </div>

      {dispatchGate}
      {!readOnly && !locked && label === "main" && <FleetTaskNotice task={task} />}

      {frozen && <p role="status" className="text-xs text-[var(--taomni-warning-text)]">
        {t("orchestration.restoredRunFrozen")}
      </p>}

      {frozen && run && connected && label === "main" &&
        <FleetContinueRun key={JSON.stringify([generation, run.id, run.createdAtMs, task.id])} source={run} />}

      {planCancelled && <p role="status" className="text-xs text-[var(--taomni-warning-text)]">
        {t("orchestration.cancelledPlanNoRetry")}
      </p>}

      {archived && <p role="status" className="text-xs text-[var(--taomni-warning-text)]">
        {t("orchestration.archivedRunReadonly")}
      </p>}

      {archived && run && connected && !locked && label === "main" &&
        <div key={JSON.stringify([generation, epoch, run.id, run.createdAtMs, task.id])} className="flex flex-wrap gap-2">
          <FleetRetention runId={run.id} generation={generation} />
          {recovery && <FleetWorktreeRecovery runId={run.id} generation={generation} epoch={epoch} />}
          {retirement && <FleetArtifactRetirement runId={run.id} generation={generation} epoch={epoch} />}
          {expiry && <FleetUndoExpiry runId={run.id} generation={generation} epoch={epoch} />}
        </div>}

      {connected && label === "main" && proposals && !frozen && !task.planOnly &&
        task.requestedScope?.includes("document.edit") &&
        <FleetDocumentHistory generation={generation} taskId={task.id} />}

      {connected && !readOnly && !locked && label === "main" && run?.state === "active" && (task.subCoordinator || task.additionalCoordinator || task.coordinatorHistory) &&
        <FleetSubCoordinator task={task} generation={generation} epoch={epoch} />}
      {connected && !readOnly && !locked && label === "main" && run?.state === "active" && task.acpOutputPeerRef &&
        <FleetAcpOutput task={task} generation={generation} epoch={epoch} />}
      {ptyPlan && ptyPreset && !readOnly && !task.planOnly && task.activeDispatchId &&
        task.state === "running" && task.slotHeld && task.dispatchState === "active" &&
        <FleetPtyReview key={ptyPlan} owner={terminalOwner.current} generation={generation} taskId={task.id} dispatchId={task.activeDispatchId} preset={ptyPreset} />}
      {modelReview && !readOnly && !task.planOnly && task.activeDispatchId &&
        task.dispatchState === "active" && <FleetModelReview agentId={task.agentId} taskId={task.id}
          dispatchId={task.activeDispatchId} generation={generation} />}

      {task.review && <SectionTabs className="flex gap-4 border-b border-[var(--taomni-card-border)]" aria-label={t("orchestration.thread")}>
        {([false, true] as const).map((changes) => (
          <button key={String(changes)} type="button" data-testid={changes ? "fleet-changes" : "fleet-thread"}
            {...sectionTab(changesOnly === changes)}
            className="border-b-2 border-transparent px-1 pb-2 text-xs aria-selected:border-[var(--taomni-accent)] aria-selected:font-semibold aria-selected:text-[var(--taomni-accent)]"
            onClick={() => setChangesOnly(changes)}>
            {t(changes ? "orchestration.changes" : "orchestration.thread")}
          </button>
        ))}
      </SectionTabs>}
      <fieldset disabled={!connected} className="min-w-0 space-y-4">
      <div className={changesOnly && task.review ? "hidden" : "contents"}>
      {task.failureReason === "EXIT_UNVERIFIED" && <p role="status" className="text-xs text-[var(--taomni-warning-text)]">{t("orchestration.fenced")}</p>}
      {task.planOnly && run && run.state === "active" && task.state === "ready" && (
        <section
          data-testid="fleet-plan-approval-card"
          className="rounded border border-[var(--taomni-info-border)] bg-[var(--taomni-panel-bg)] p-3.5 space-y-2.5"
        >
          <div className="text-xs font-semibold text-[var(--taomni-info-text)]">
            {t("orchestration.planApprovalTitle")}
          </div>
          {presetIssue ? <p role="status" data-testid="fleet-plan-preset-blocked" className="text-xs text-[var(--taomni-warning-text)]">
            {t(presetIssue)}
          </p> : <p className="text-xs text-[var(--taomni-text-muted)]">
            {t(run.leadAgent === "Taomni Built-in" ? "orchestration.limited" : "orchestration.planApprovalDesc")}
          </p>}
          <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
            <dt className="text-[var(--taomni-text-muted)]">{t("orchestration.newRunProject")}</dt>
            <dd className="font-mono break-all text-[var(--taomni-text)]">{run.projectId}</dd>
            <dt className="text-[var(--taomni-text-muted)]">{t("orchestration.newRunBaseRef")}</dt>
            <dd className="font-mono text-[var(--taomni-text)]">{run.baseRef}</dd>
            <dt className="text-[var(--taomni-text-muted)]">{t("orchestration.newRunObjective")}</dt>
            <dd className="text-[var(--taomni-text)]">{run.objective}</dd>
            {task.requestedScope && task.requestedScope.length > 0 && (
              <>
                <dt className="text-[var(--taomni-text-muted)]">{t("orchestration.scope")}</dt>
                <dd className="font-mono text-[var(--taomni-text)]">{task.requestedScope.join(", ")}</dd>
              </>
            )}
          </dl>
          {!presetIssue && <>
          {task.requestedScope?.includes("worktree:write") && <label className="block">
            {t("orchestration.approvedScope")}
            <select className="taomni-input w-full" data-testid="fleet-plan-grant"
              value={editTask === task.id ? "edit" : "read"} disabled={Boolean(busyAction) || sample.active}
              onChange={(event) => setEditTask(event.target.value === "edit" ? task.id : null)}>
              <option value="read">{t("orchestration.scopeRead")}</option>
              <option value="edit">{t("orchestration.scopeEdit")}</option>
            </select>
          </label>}
          {redisPlan && <label className="flex min-h-6 items-center gap-2">
            <input className="taomni-checkbox" type="checkbox" data-testid="fleet-approve-redis-version"
              checked={redisTarget === redisPlan} disabled={Boolean(busyAction)}
              onChange={(event) => setRedisTarget(event.target.checked ? redisPlan : null)} />
            {t("orchestration.approveRedisVersion")}
          </label>}
          {sqlitePlan && <label className="flex min-h-6 items-center gap-2">
            <input className="taomni-checkbox" type="checkbox" data-testid="fleet-approve-sqlite-description"
              checked={sqliteTarget === sqlitePlan} disabled={Boolean(busyAction)}
              onChange={(event) => setSqliteTarget(event.target.checked ? sqlitePlan : null)} />
            {t("orchestration.approveSqliteDescription")}
          </label>}
          {docxPlan && <label className="flex min-h-6 items-center gap-2">
            <input className="taomni-checkbox" type="checkbox" data-testid="fleet-approve-docx-read"
              checked={docxTarget === docxPlan} disabled={Boolean(busyAction)}
              onChange={(event) => setDocxTarget(event.target.checked ? docxPlan : null)} />
            {t("orchestration.approveDocxRead")}
          </label>}
          {documentPlan && <label className="flex min-h-6 items-center gap-2">
            <input className="taomni-checkbox" type="checkbox" data-testid="fleet-approve-document-edit"
              checked={documentTarget === documentPlan} disabled={Boolean(busyAction)}
              onChange={(event) => setDocumentTarget(event.target.checked ? documentPlan : null)} />
            {t("orchestration.approveDocumentEdit")}
          </label>}
          {job && (jobPlan ? <label className="flex min-h-6 items-center gap-2">
            <input className="taomni-checkbox" type="checkbox" data-testid="fleet-approve-job"
              checked={jobTarget === jobPlan} disabled={Boolean(busyAction)}
              onChange={(event) => setJobTarget(event.target.checked ? jobPlan : null)} />
            {t(stepsAllowed ? "orchestration.stepsApproval"
              : renameAllowed ? "orchestration.headerRenameApproval"
              : headersAllowed ? "orchestration.headersApproval"
              : headerAllowed ? "orchestration.headerApproval" : localApprovals[job])}
          </label> : <p role="alert">{t("orchestration.jobChanged")}</p>)}
          {remoteFailed && <p role="alert">{t("orchestration.remotePlanUnconfirmed")}</p>}
          {database && !remoteFailed && (dbPlan ? <label className="flex min-h-6 items-center gap-2">
            <input className="taomni-checkbox" type="checkbox" data-testid={"fleet-approve-" + databaseOptions[database].id}
              checked={dbTarget === dbPlan} disabled={Boolean(busyAction)}
              onChange={(event) => setDbTarget(event.target.checked && (!remoteSessionAction(database) || remoteOwner.current()) ? dbPlan : null)} />
            {t(databaseOptions[database].approve)}
          </label> : <p role="alert">{t(remoteSessionAction(database) ? "orchestration.remoteSessionChanged" : "orchestration.dbChanged")}</p>)}
          {delegation.control}
          {textPeer !== undefined && <p data-testid="fleet-acp-text-approval" className="break-words"
            role={textPending && textCheck !== "pending" ? "alert" : "status"}>
            {textPending || !textPeer ? t(textNotice) : <>
              {t(peerDescription(textPeer), { name: textPeer.name, version: textPeer.version })}{" "}
              {t(workspacePeer(textPeer) ? "orchestration.acpWorkspaceScope" : "orchestration.acpTextScope")}
              {(textPeer.isolation === "linux-bwrap-text-v1" || textPeer.inlineWorkspace) && <span className="block" data-testid="fleet-acp-linux-boundary">
                {t("orchestration.acpLinuxPair")} <bdi className="select-text break-all font-mono">{textPeer.peerRef}</bdi>
              </span>}
            </>}
          </p>}
          {sample.control}
          {attachment.control}
          {terminal && (ptyPlan && ptyPreset ? <label className="flex min-h-6 items-center gap-2">
            <input className="taomni-checkbox" type="checkbox" data-testid="fleet-approve-pty"
              checked={ptyTarget === ptyPlan} disabled={Boolean(busyAction)}
              onChange={(event) => setPtyTarget(event.target.checked && terminalOwner.current() ? ptyPlan : null)} />
            <span>{t("orchestration.ptyApprove", { name: ptyPreset.name, version: ptyPreset.version })}
              {ptyPreset.maxInputs && " " + t("orchestration.ptyLimit", { max: ptyPreset.maxInputs })}
              {ptyPreset.captureBytes && <span className="block" data-testid="fleet-pty-capture-notice">
                {t("orchestration.ptyCapturePlan")}
              </span>}</span>
          </label> : <p role="alert">{t("orchestration.ptyChanged")}</p>)}
          {modelReview && !modelPlan.check && task.agentId === "ACP · Gemini" && <FleetGeminiPlan task={task} run={run}
            generation={generation} active={busyAction} setActive={setBusyAction} clearApproval={modelPlan.clear} />}
          {modelPlan.controls}
          {branches.control}
          {directoryPlan && <label className="flex min-h-6 items-center gap-2">
            <input className="taomni-checkbox" type="checkbox" data-testid="fleet-approve-directory"
              checked={directoryTarget === directoryPlan} disabled={Boolean(busyAction)}
              onChange={(event) => setDirectoryTarget(event.target.checked ? directoryPlan : null)} />
            {t("orchestration.approveDirectory")}
          </label>}
          {fileStatPlan && <label className="flex min-h-6 items-center gap-2">
            <input className="taomni-checkbox" type="checkbox" data-testid="fleet-approve-file-stat"
              checked={fileStatTarget === fileStatPlan} disabled={Boolean(busyAction)}
              onChange={(event) => setFileStatTarget(event.target.checked ? fileStatPlan : null)} />
            {t("orchestration.approveFileStat")}
          </label>}
          </>}
          <div className="flex items-center gap-2">
            {!presetIssue && run.leadAgent !== "Taomni Built-in" && (
              <Button
                variant="primary"
                data-testid="fleet-plan-approve"
                busy={busyAction === "plan-approve"}
                disabled={!connected || branches.pending || directoryUnverified || textPending || attachment.missing || sample.missing || delegation.missing || dbPending || jobPending || needsPtyReview || Boolean(busyAction) || modelPlan.missing}
                onClick={() => {
                  if ((textPeer !== undefined && !textOwner.current())
                    || (remoteSessionAction(database) && !remoteOwner.current()) || (terminal && !terminalOwner.current())
                    || !canMutateCurrentRun() || !branches.current() || directoryUnverified || textPending || attachment.missing || sample.missing || delegation.missing || dbPending || jobPending || needsPtyReview || !modelPlan.current()) return;
                  const input = sample.submit();
                  if (sample.active && !input) return;
                  setBusyAction("plan-approve");
                  const scope = ["worktree:read"];
                  if (editTask === task.id && task.requestedScope?.includes("worktree:write")) scope.push("worktree:write");
                  if (redisPlan && redisTarget === redisPlan) scope.push("redis.info_readonly");
                  if (sqlitePlan && sqliteTarget === sqlitePlan) scope.push("db.describe_table");
                  if (docxPlan && docxTarget === docxPlan) scope.push("viewer.read_docx");
                  if (documentPlan && documentTarget === documentPlan) scope.push("document.edit");
                  if (job && jobPlan && jobTarget === jobPlan) scope.push(job);
                  if (database && dbPlan && dbTarget === dbPlan) scope.push(database);
                  if (delegation.review) scope.push("delegate.task");
                  if (delegation.childStatus) scope.push("delegate.status");
                  if (ptyPlan && ptyTarget === ptyPlan) scope.push("pty.review");
                  if (modelPlan.requested) {
                    scope.push("model.request");
                    modelPlan.consume();
                  }
                  if (fileStatPlan && fileStatTarget === fileStatPlan) scope.push("fs.stat");
                  if (directoryPlan && directoryTarget === directoryPlan) scope.push("fs.list");
                  if (branches.approved) {
                    scope.push("git.list_branches");
                    branches.consume();
                  }
                  void approvePlan(run.id, "approve", run.projectId, run.baseRef, scope, delegation.review, attachment.decision,
                    ...(input ? [input] as const : [] as const))
                    .then((ok) => {
                      if (!ok && remoteSessionAction(database) && remoteOwner.current()) setUnconfirmedRemote(dbPlan);
                      if (!ok && attachment.decision) attachment.failed();
                      if (input) sample.resolved(ok);
                    })
                    .finally(() => setBusyAction(null));
                }}
              >
                {t("orchestration.planApproveRun")}
              </Button>
            )}
            <Button
              variant="danger"
              data-testid="fleet-plan-cancel"
              busy={busyAction === "plan-cancel"}
              disabled={!connected || attachment.picking || Boolean(busyAction)
                || textCheck === "pending" || textCheck === "received"
                || modelPlan.check?.status === "pending" || modelPlan.check?.status === "received"}
              onClick={() => {
                if (!canMutateCurrentRun()) return;
                setBusyAction("plan-cancel");
                void approvePlan(run.id, "cancel", run.projectId, run.baseRef).finally(() => setBusyAction(null));
              }}
            >
              {t("orchestration.planCancelRun")}
            </Button>
          </div>
        </section>
      )}
      {job && !task.planOnly && label === "main" && !locked && connected && run &&
        <FleetLocalAction key={JSON.stringify([generation, epoch, task.id, task.revision, task.activeDispatchId, task.dispatchState,
          task.state, task.agentId, run.state, job, jobAllowed, readOnly])}
          generation={generation} epoch={epoch} action={job} task={task} readOnly={readOnly || !jobAllowed || run.state !== "active"} />}
      {database && !task.planOnly && label === "main" && !locked && connected && run &&
        <FleetDatabaseSession key={JSON.stringify([generation, epoch, task.id, task.revision, task.activeDispatchId, task.dispatchState, task.state, task.agentId, run.state, database, dbAllowed])}
          treeContinuity={treeContinuity} generation={generation} epoch={epoch} task={task} readOnly={readOnly || !dbAllowed || run.state !== "active"} />}
      {connected && !readOnly && !locked && label === "main" && run && !task.planOnly &&
        <FleetSqliteReceipts key={JSON.stringify([generation, epoch, task.runId, task.id])}
          task={task} active={run.state === "active"} />}
      {approval && <fieldset disabled={readOnly} className="min-w-0 space-y-2">
        {total > 1 && <div className="flex flex-wrap items-center gap-2">
          <Button data-testid="fleet-approval-prev" disabled={index === 0 || !!busyAction}
            onClick={() => select(index - 1)}>{t("orchestration.ticketPrevious")}</Button>
          <span role="status" data-testid="fleet-approval-position">
            {t("orchestration.ticketPosition", { current: index + 1, total })}
          </span>
          <Button data-testid="fleet-approval-next" disabled={index + 1 >= total || !!busyAction}
            onClick={() => select(index + 1)}>{t("orchestration.ticketNext")}</Button>
        </div>}
        <FleetApproval key={JSON.stringify([approval.id, approval.revision, approval.previewHash])}
          approval={approval} branch={task.branch} busy={busyAction} decide={handleApproval} readOnly={readOnly} />
      </fieldset>}

      {question && (
        <section
          data-testid="fleet-question-card"
          className="rounded border border-[var(--taomni-info-border)] bg-[var(--taomni-panel-bg)] p-3.5 space-y-2.5"
        >
          <div className="inline-flex items-center gap-1.5 text-xs font-semibold text-[var(--taomni-info-text)]">
            <HelpCircle className="size-4" />
            {t("orchestration.questionTitle")}
          </div>
          <p className="text-xs text-[var(--taomni-text)]">{question.body}</p>
          <p className="text-xs text-[var(--taomni-text-muted)]">
            {task.agentId} · {t("orchestration.responders")} {question.allowedResponders.join(", ") || "—"}
          </p>
          {question.status === "open" && questionExpired && <p>{t("orchestration.expired")}</p>}
          {question.status === "open" ? (
            <div className="space-y-2">
              <textarea
                data-testid="fleet-question-input"
                rows={2}
                aria-label={t("orchestration.questionTitle")}
                onKeyDown={(event) => submitChord(event, () => void handleAnswer())}
                readOnly={!canAnswer || busyAction === "answer"}
                value={answerText}
                onChange={(e) => setAnswerText(e.target.value)}
                placeholder={t("orchestration.questionPlaceholder")}
                className="w-full rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] p-2 text-xs text-[var(--taomni-text)] focus:outline-none"
              />
              <Button
                variant="primary"
                data-testid="fleet-question-submit"
                busy={busyAction === "answer"}
                disabled={!canAnswer || !answerText.trim()}
                onClick={() => void handleAnswer()}
              >
                {t("orchestration.questionSubmit")}
              </Button>
            </div>
          ) : (
            <div data-testid="fleet-question-answered" className="text-xs text-[var(--taomni-success-text)]">
              {t(task.review?.path === "plan.json" ? "orchestration.saved" : "orchestration.questionAnswered")}: {question.answerBody}
            </div>
          )}
        </section>
      )}

      <FleetHandoff source={task} />

      {(task.uiKind === "unknown" || task.failureReason === "EFFECT_UNKNOWN" || reconciled) && (
        <section
          data-testid="fleet-unknown-card"
          className="rounded border border-[var(--taomni-danger-border)] bg-[var(--taomni-panel-bg)] p-3.5 space-y-2.5"
        >
          <div className="inline-flex items-center gap-1.5 text-xs font-semibold text-[var(--taomni-danger-text)]">
            <AlertTriangle className="size-4" />
            {t("orchestration.unknownTitle")}
          </div>
          <p className="text-xs text-[var(--taomni-text-muted)]">{t("orchestration.unknownDesc")}</p>
          <p className="text-xs">{t("orchestration.execution")} · {task.dispatchState ?? t("orchestration.unknown")}</p>
          {task.operationId && <p className="text-xs">{t("orchestration.effect")} · {task.operationId}</p>}
          {reconciled ? (
            <div data-testid="fleet-unknown-resolved" className="text-xs font-medium text-[var(--taomni-success-text)]">
              {t("orchestration.unknownResolved")}
            </div>
          ) : (
            <div className="flex items-center gap-2">
              <Button
                variant="primary"
                data-testid="fleet-unknown-confirm"
                onClick={() => void onReconcileUnknown(task.id, true)}
              >
                {t("orchestration.unknownConfirmDone")}
              </Button>
              <Button
                variant="danger"
                data-testid="fleet-unknown-fail"
                onClick={() => void onReconcileUnknown(task.id, false)}
              >
                {t("orchestration.unknownMarkFailed")}
              </Button>
            </div>
          )}
        </section>
      )}

      </div>
      {task.review && (
        <fieldset disabled={readOnly} className="min-w-0">
        <FleetDiffReview
          task={task}
          review={task.review}
          annotations={taskAnnotations}
          allTaskAnnotations={allTaskAnnotations}
          rangeMin={rangeMin}
          rangeMax={rangeMax}
          side={selSide}
          validRange={validRange}
          noteText={noteText}
          busyAction={busyAction}
          connected={connected && !readOnly}
          onSelectLine={handleSelectLine}
          onNoteChange={setNoteText}
          onSubmitChord={submitChord}
          onAddNote={handleAddNote}
          onSendBatch={() => { if (canMutateCurrentRun()) onSendAnnotations(task.id); }}
          onDiscard={(id) => { if (canMutateCurrentRun()) void discard(id); }}
          onResolve={(id) => { if (canMutateCurrentRun()) onResolveAnnotation(id); }}
          onMarkViewed={(sid, blob) => { if (canMutateCurrentRun()) void markReviewViewed(sid, blob); }}
        />
        </fieldset>
      )}
      </fieldset>
    </div>
  );
}
