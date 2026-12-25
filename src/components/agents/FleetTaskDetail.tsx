import { useState, type KeyboardEvent } from "react";
import {
  AlertTriangle,
  Check,
  FileDiff,
  GitBranch,
  HelpCircle,
  MessageSquarePlus,
  RotateCcw,
  Send,
  Square,
} from "lucide-react";
import { useT } from "../../lib/i18n";
import type {
  OrchestrationApproval,
  OrchestrationQuestion,
  OrchestrationTask,
} from "../../lib/orchestration/ipc";
import { useOrchestrationStore, type DiffAnnotation } from "../../stores/orchestrationStore";
import { SectionTabs, sectionTab } from "../ui/SectionTabs";
import { FleetApproval, useDeadline } from "./FleetApproval";
import { Button } from "../ui/Button";

function submitChord(e: KeyboardEvent<HTMLTextAreaElement>, submit: () => void) {
  const mac = /Mac/.test(navigator.platform);
  if (e.key !== "Enter" || e.repeat || e.shiftKey || e.altKey || e.nativeEvent.isComposing ||
      e.nativeEvent.keyCode === 229 || !(mac ? e.metaKey : e.ctrlKey)) return;
  e.preventDefault();
  submit();
}

interface FleetTaskDetailProps {
  task: OrchestrationTask | undefined;
  approval: OrchestrationApproval | undefined;
  question: OrchestrationQuestion | undefined;
  annotations: DiffAnnotation[];
  handoffConfirmed: boolean;
  reconciled: boolean;
  onDecideApproval: (approval: OrchestrationApproval, decision: "allow" | "deny") => Promise<boolean>;
  onAnswerQuestion: (question: OrchestrationQuestion, body: string) => Promise<boolean>;
  onConfirmHandoff: (taskId: string) => void;
  onReconcileUnknown: (taskId: string, confirmed: boolean) => Promise<void>;
  onStopTask: (taskId: string) => Promise<void>;
  onRetryTask: (taskId: string) => Promise<void>;
  onAddAnnotation: (taskId: string, filePath: string, startLine: number, endLine: number, body: string) => boolean | Promise<boolean>;
  onSendAnnotations: (taskId: string) => void;
  onResolveAnnotation: (annotationId: string) => void;
}

export function FleetTaskDetail({
  task,
  approval,
  question,
  annotations,
  handoffConfirmed,
  reconciled,
  onDecideApproval,
  onAnswerQuestion,
  onConfirmHandoff,
  onReconcileUnknown,
  onStopTask,
  onRetryTask,
  onAddAnnotation,
  onSendAnnotations,
  onResolveAnnotation,
}: FleetTaskDetailProps) {
  const t = useT();
  const [changesOnly, setChangesOnly] = useState(false);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const generation = useOrchestrationStore((s) => s.generation);
  const connected = useOrchestrationStore((s) => s.connected);
  const discard = useOrchestrationStore((s) => s.discardAnnotation);
  const run = useOrchestrationStore((s) => s.runs.find((row) => row.id === task?.runId));
  const questionExpired = useDeadline(question?.deadlineAtMs);
  const canAnswer = question?.status === "open" && !questionExpired &&
    (!question.allowedResponders.length || question.allowedResponders.includes("human"));
  const label = useOrchestrationStore((s) => s.windowLabel);
  const draftKey = JSON.stringify([task?.id, task?.activeDispatchId, task?.review?.id]);
  const answerKey = JSON.stringify([task?.id, question?.dispatchId, question?.id, question?.revision]);
  const draft = useOrchestrationStore((s) => s.drafts[draftKey]);
  const answerText = useOrchestrationStore((s) => s.drafts[answerKey]?.text ?? "");
  const firstLine = task?.review?.lines[0]?.line ?? 1;
  const { text: noteText = "", start: selStart = firstLine, end: selEnd = firstLine } = draft ?? {};
  const write = (key: string, text: string, start = 1, end = start) => {
    if (useOrchestrationStore.getState().generation !== generation) return;
    useOrchestrationStore.setState((s) => ({ drafts: { ...s.drafts, [key]: { text, start, end } } }));
  };
  const setAnswerText = (value: string) => write(answerKey, value);
  const setNoteText = (value: string) => write(draftKey, value, selStart, selEnd);

  if (!task) {
    return (
      <div data-testid="fleet-detail-empty" className="flex flex-1 items-center justify-center p-8 text-xs text-[var(--taomni-text-muted)]">
        {t("orchestration.selectTaskHint")}
      </div>
    );
  }

  const taskAnnotations = annotations.filter((a) => a.taskId === task.id && a.snapshotId === task.review?.id);
  const draftCount = taskAnnotations.filter((a) => a.status === "draft").length;
  const canStop = task.dispatchState !== "stopping" && task.dispatchState !== "fenced" && (task.state === "running" || task.state === "waiting_input");
  const canRetry = !task.retryBlocked && task.failureReason !== "EFFECT_UNKNOWN" && task.uiKind !== "unknown" &&
    (task.state === "failed" || task.state === "circuit_broken" || task.state === "cancelled");

  const handleApproval = async (decision: "allow" | "deny") => {
    if (!connected || !approval || busyAction || approval.ownerLabel !== label) return;
    setBusyAction(decision);
    try {
      await onDecideApproval(approval, decision);
    } finally {
      setBusyAction(null);
    }
  };

  const handleAnswer = async () => {
    if (!connected || !canAnswer || !question || busyAction || !answerText.trim()) return;
    setBusyAction("answer");
    try {
      const ok = await onAnswerQuestion(question, answerText);
      if (ok && useOrchestrationStore.getState().drafts[answerKey]?.text === answerText) setAnswerText("");
    } finally {
      setBusyAction(null);
    }
  };

  const handleSelectLine = (lineNum: number, shiftKey: boolean) => {
    write(draftKey, noteText, shiftKey ? selStart : lineNum, lineNum);
  };

  const handleAddNote = () => {
    if (!connected || !noteText.trim() || !task.review || busyAction) return;
    const result = onAddAnnotation(task.id, task.review.path, selStart, selEnd, noteText);
    if (typeof result === "boolean") {
      if (result) setNoteText("");
      return;
    }
    setBusyAction("note");
    void result.then((ok) => {
      if (ok && useOrchestrationStore.getState().drafts[draftKey]?.text === noteText) setNoteText("");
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
          {(task.summary || task.progressNote) && <p className="text-xs text-[var(--taomni-text-muted)]">{task.summary || task.progressNote}</p>}
        </div>
        <div className="flex shrink-0 items-center gap-1.5">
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
              onClick={() => void onRetryTask(task.id)}
              className="inline-flex items-center gap-1 px-2.5 py-1 text-xs"
            >
              <RotateCcw className="size-3" />
              {t("orchestration.actionRetry")}
            </Button>
          )}
        </div>
      </div>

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
      {approval && <FleetApproval approval={approval} branch={task.branch} busy={busyAction} decide={handleApproval} />}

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

      {(task.uiKind === "handoff" || handoffConfirmed) && (
        <section
          data-testid="fleet-handoff-card"
          className="rounded border border-[var(--taomni-protocol-violet)] bg-[var(--taomni-panel-bg)] p-3.5 space-y-2"
        >
          <div className="text-xs font-semibold text-[var(--taomni-protocol-violet)]">{t("orchestration.handoffTitle")}</div>
          <p className="text-xs text-[var(--taomni-text-muted)]">{t("orchestration.handoffPrivacyNote")}</p>
          {task.handoff && <dl className="space-y-1 text-xs">
            <dt>{t("orchestration.handoffTarget")}</dt><dd>{task.handoff.recipient}</dd>
            <dt>{t("orchestration.handoffData")}</dt><dd>{task.handoff.fields.join(", ")}</dd>
          </dl>}
          {handoffConfirmed ? (
            <div data-testid="fleet-handoff-confirmed" className="text-xs font-medium text-[var(--taomni-success-text)]">
              {t("orchestration.handoffConfirmed")}
            </div>
          ) : (
            <Button
              variant="primary"
              data-testid="fleet-handoff-approve"
              disabled={!task.handoff?.recipient || !task.handoff.fields.length}
              onClick={() => onConfirmHandoff(task.id)}
            >
              {t("orchestration.handoffApprove")}
            </Button>
          )}
        </section>
      )}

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
      {task.review && <section
        data-testid="fleet-diff-review"
        className="rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)] overflow-hidden"
      >
        <div className="flex flex-wrap items-center justify-between gap-1 border-b border-[var(--taomni-card-border)] px-3 py-2 text-xs">
          <span className="inline-flex items-center gap-1.5 font-medium text-[var(--taomni-text)]">
            <FileDiff className="size-3.5" />
            {task.review.path === "plan.json" ? t("orchestration.planReview") : t("orchestration.diffReviewTitle")} · {task.review.path}
          </span>
          <span className="text-ui-small text-[var(--taomni-text-muted)]">{t("orchestration.diffSelectLinesHint")}</span>
        </div>
        <div className="overflow-x-auto font-mono text-ui-small leading-5 bg-[var(--taomni-bg)]">
          {task.review.lines.map((row) => {
            const inSel = row.line >= rangeMin && row.line <= rangeMax;
            const rowTone =
              row.kind === "add"
                ? "bg-[var(--taomni-success-bg)]"
                : row.kind === "del"
                  ? "bg-[var(--taomni-danger-bg)]"
                  : "";
            return (
              <div
                key={row.line}
                className={`flex items-center px-2 ${rowTone} ${inSel ? "ring-1 ring-inset ring-[var(--taomni-accent)]" : ""}`}
              >
                <button
                  type="button"
                  data-testid={`fleet-diff-line-${row.line}`}
                  aria-pressed={inSel}
                  onKeyDown={(event) => {
                    if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229 || !event.shiftKey) return;
                    if (event.key === "Enter" || event.key === " ") {
                      event.preventDefault();
                      handleSelectLine(row.line, true);
                    }
                  }}
                  onClick={(e) => handleSelectLine(row.line, e.shiftKey)}
                  className="w-10 shrink-0 select-none text-right pr-3 text-[var(--taomni-text-muted)] hover:text-[var(--taomni-text)]"
                >
                  {row.line}
                </button>
                <span className="w-4 shrink-0 text-[var(--taomni-text-muted)]">
                  {row.kind === "add" ? "+" : row.kind === "del" ? "-" : " "}
                </span>
                <span className="whitespace-pre text-[var(--taomni-text)]">{row.text}</span>
              </div>
            );
          })}
        </div>
        <div className="border-t border-[var(--taomni-card-border)] p-3 space-y-2">
          <div className="flex flex-wrap items-center gap-2">
            <span className="font-mono text-ui-small text-[var(--taomni-text-muted)]">
              L{rangeMin}–L{rangeMax}
            </span>
            <textarea
              rows={2}
              onKeyDown={(event) => submitChord(event, handleAddNote)}
              aria-label={t("orchestration.diffCommentPlaceholder")}
              data-testid="fleet-diff-note-input"
              value={noteText}
              onChange={(e) => setNoteText(e.target.value)}
              placeholder={t("orchestration.diffCommentPlaceholder")}
              className="flex-1 rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2 py-1 text-xs text-[var(--taomni-text)] focus:outline-none"
            />
            <Button
              data-testid="fleet-diff-add-note"
              busy={busyAction === "note"}
              disabled={!noteText.trim()}
              onClick={handleAddNote}
              className="inline-flex items-center gap-1 px-2.5 py-1 text-xs"
            >
              <MessageSquarePlus className="size-3.5" />
              {t("orchestration.diffAddAnnotation")}
            </Button>
            {draftCount > 0 && (
              <Button
                variant="primary"
                data-testid="fleet-diff-send-batch"
                onClick={() => onSendAnnotations(task.id)}
                className="inline-flex items-center gap-1 px-2.5 py-1 text-xs"
              >
                <Send className="size-3.5" />
                {t("orchestration.diffSendBatch", { count: draftCount })}
              </Button>
            )}
          </div>

          {taskAnnotations.length > 0 && (
            <div className="space-y-1.5 pt-1">
              {taskAnnotations.map((ann) => (
                <div
                  key={ann.id}
                  data-testid={`fleet-diff-annotation-${ann.status}`}
                  className="flex items-center justify-between gap-2 rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2.5 py-1.5 text-xs"
                >
                  <div className="min-w-0">
                    <span className="font-mono text-ui-small text-[var(--taomni-text-muted)] mr-2">
                      L{ann.startLine}–L{ann.endLine}
                    </span>
                    <span className="text-[var(--taomni-text)]">{ann.body}</span>
                  </div>
                  <div className="flex shrink-0 items-center gap-2">
                    <span className="text-ui-small text-[var(--taomni-text-muted)]">
                      {ann.status === "draft"
                        ? t("orchestration.diffDraft")
                        : ann.status === "sent"
                          ? t(task.review?.path === "plan.json" ? "orchestration.draftQueued" : "orchestration.diffSent")
                          : ann.status === "outdated"
                            ? t("orchestration.diffOutdated")
                            : t("orchestration.diffResolved")}
                    </span>
                    {ann.status === "draft" ? (
                      <Button data-testid="fleet-diff-discard" onClick={() => discard(ann.id)}>{t("orchestration.discard")}</Button>
                    ) : ann.status !== "resolved" && (
                      <Button
                        data-testid="fleet-diff-resolve-note"
                        onClick={() => onResolveAnnotation(ann.id)}
                        className="inline-flex items-center gap-1 px-2 py-0.5 text-ui-small"
                      >
                        <Check className="size-3" />
                        {t("orchestration.diffResolve")}
                      </Button>
                    )}
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>
      </section>}
      </fieldset>
    </div>
  );
}
