import type { KeyboardEvent } from "react";
import { Check, Eye, FileDiff, MessageSquarePlus, Send } from "lucide-react";
import { useT } from "../../lib/i18n";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import type { DiffAnnotation } from "../../stores/orchestrationStore";
import { Button } from "../ui/Button";

interface FleetDiffReviewProps {
  task: OrchestrationTask;
  review: NonNullable<OrchestrationTask["review"]>;
  annotations: DiffAnnotation[];
  allTaskAnnotations: DiffAnnotation[];
  rangeMin: number;
  rangeMax: number;
  noteText: string;
  busyAction: string | null;
  connected: boolean;
  onSelectLine: (lineNum: number, shiftKey: boolean) => void;
  onNoteChange: (value: string) => void;
  onSubmitChord: (event: KeyboardEvent<HTMLTextAreaElement>, submit: () => void) => void;
  onAddNote: () => void;
  onSendBatch: () => void;
  onDiscard: (id: string) => void;
  onResolve: (id: string) => void;
  onMarkViewed: (snapshotId: string, reviewedBlob: string) => void;
}

export function FleetDiffReview({
  task,
  review,
  annotations,
  allTaskAnnotations,
  rangeMin,
  rangeMax,
  noteText,
  busyAction,
  connected,
  onSelectLine,
  onNoteChange,
  onSubmitChord,
  onAddNote,
  onSendBatch,
  onDiscard,
  onResolve,
  onMarkViewed,
}: FleetDiffReviewProps) {
  const t = useT();
  const draftCount = annotations.filter((a) => a.status === "draft").length;
  const outdatedAnnotations = allTaskAnnotations.filter((a) => a.status === "outdated");
  const visibleAnnotations = [
    ...annotations,
    ...outdatedAnnotations.filter((o) => !annotations.some((a) => a.id === o.id)),
  ];

  return (
    <section
      data-testid="fleet-diff-review"
      className="rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)] overflow-hidden"
    >
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[var(--taomni-card-border)] px-3 py-2 text-xs">
        <div className="flex flex-wrap items-center gap-2 min-w-0">
          <span className="inline-flex items-center gap-1.5 font-medium text-[var(--taomni-text)]">
            <FileDiff className="size-3.5" />
            {review.path === "plan.json"
              ? t("orchestration.planReview")
              : t("orchestration.diffReviewTitle")}{" "}
            · {review.path}
          </span>
          {review.oldPath && review.oldPath !== review.path && (
            <span
              data-testid="fleet-diff-renamed"
              className="rounded bg-[var(--taomni-hover)] px-1.5 py-0.5 text-ui-small text-[var(--taomni-text-muted)]"
            >
              {t("orchestration.diffRenamedFrom", { oldPath: review.oldPath })}
            </span>
          )}
        </div>
        <div className="flex items-center gap-2">
          {review.reviewedBlob && (
            <Button
              data-testid="fleet-diff-viewed-toggle"
              aria-pressed={Boolean(review.viewed)}
              disabled={!connected || Boolean(review.viewed)}
              onClick={() => onMarkViewed(review.id, review.reviewedBlob!)}
              className="inline-flex items-center gap-1 px-2 py-0.5 text-ui-small"
            >
              <Eye className="size-3" />
              {review.viewed ? t("orchestration.diffViewed") : t("orchestration.diffMarkViewed")}
            </Button>
          )}
          <span className="text-ui-small text-[var(--taomni-text-muted)]">
            {t("orchestration.diffSelectLinesHint")}
          </span>
        </div>
      </div>

      {task.state === "completed" && (
        <div
          data-testid="fleet-diff-followup-notice"
          className="border-b border-[var(--taomni-card-border)] bg-[var(--taomni-info-bg)] px-3 py-1.5 text-ui-small text-[var(--taomni-info-text)]"
        >
          {t("orchestration.diffFollowupNotice")}
        </div>
      )}

      <div className="overflow-x-auto font-mono text-ui-small leading-5 bg-[var(--taomni-bg)]">
        {review.lines.map((row, idx) => {
          const inSel = row.line >= rangeMin && row.line <= rangeMax;
          const rowTone =
            row.kind === "add"
              ? "bg-[var(--taomni-success-bg)]"
              : row.kind === "del"
                ? "bg-[var(--taomni-danger-bg)]"
                : "";
          return (
            <div
              key={`${row.line}-${row.kind}-${idx}`}
              className={`flex items-center px-2 ${rowTone} ${inSel ? "ring-1 ring-inset ring-[var(--taomni-accent)]" : ""}`}
            >
              <button
                type="button"
                data-testid={`fleet-diff-line-${row.line}`}
                aria-pressed={inSel}
                onKeyDown={(event) => {
                  if (
                    event.nativeEvent.isComposing ||
                    event.nativeEvent.keyCode === 229 ||
                    !event.shiftKey
                  ) {
                    return;
                  }
                  if (event.key === "Enter" || event.key === " ") {
                    event.preventDefault();
                    onSelectLine(row.line, true);
                  }
                }}
                onClick={(e) => onSelectLine(row.line, e.shiftKey)}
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
            onKeyDown={(event) => onSubmitChord(event, onAddNote)}
            aria-label={t("orchestration.diffCommentPlaceholder")}
            data-testid="fleet-diff-note-input"
            value={noteText}
            onChange={(e) => onNoteChange(e.target.value)}
            placeholder={t("orchestration.diffCommentPlaceholder")}
            className="flex-1 rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2 py-1 text-xs text-[var(--taomni-text)] focus:outline-none"
          />
          <Button
            data-testid="fleet-diff-add-note"
            busy={busyAction === "note"}
            disabled={!noteText.trim()}
            onClick={onAddNote}
            className="inline-flex items-center gap-1 px-2.5 py-1 text-xs"
          >
            <MessageSquarePlus className="size-3.5" />
            {t("orchestration.diffAddAnnotation")}
          </Button>
          {draftCount > 0 && (
            <Button
              variant="primary"
              data-testid="fleet-diff-send-batch"
              onClick={onSendBatch}
              className="inline-flex items-center gap-1 px-2.5 py-1 text-xs"
            >
              <Send className="size-3.5" />
              {t("orchestration.diffSendBatch", { count: draftCount })}
            </Button>
          )}
        </div>

        {visibleAnnotations.length > 0 && (
          <div className="space-y-1.5 pt-1">
            {visibleAnnotations.map((ann) => (
              <div
                key={ann.id}
                data-testid={`fleet-diff-annotation-${ann.status}`}
                className="rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2.5 py-1.5 text-xs space-y-1.5"
              >
                <div className="flex items-center justify-between gap-2">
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
                          ? t(
                              review.path === "plan.json"
                                ? "orchestration.draftQueued"
                                : "orchestration.diffSent",
                            )
                          : ann.status === "outdated"
                            ? t("orchestration.diffOutdated")
                            : t("orchestration.diffResolved")}
                    </span>
                    {ann.status === "draft" ? (
                      <Button data-testid="fleet-diff-discard" onClick={() => onDiscard(ann.id)}>
                        {t("orchestration.discard")}
                      </Button>
                    ) : (
                      ann.status !== "resolved" && (
                        <Button
                          data-testid="fleet-diff-resolve-note"
                          onClick={() => onResolve(ann.id)}
                          className="inline-flex items-center gap-1 px-2 py-0.5 text-ui-small"
                        >
                          <Check className="size-3" />
                          {t("orchestration.diffResolve")}
                        </Button>
                      )
                    )}
                  </div>
                </div>
                {ann.status === "outdated" && (
                  <div
                    data-testid="fleet-diff-outdated-compare"
                    className="rounded border border-[var(--taomni-warning-border)] bg-[var(--taomni-warning-bg)] p-2 text-ui-small text-[var(--taomni-warning-text)] space-y-1"
                  >
                    <div className="font-medium">
                      {t("orchestration.diffOutdatedCompare")} · {ann.filePath}
                      {ann.snapshotId ? ` (${ann.snapshotId})` : ""}
                    </div>
                    {ann.originalSnippet && (
                      <pre className="overflow-x-auto rounded bg-[var(--taomni-bg)] p-1.5 font-mono text-[var(--taomni-text)]">
                        {ann.originalSnippet}
                      </pre>
                    )}
                  </div>
                )}
              </div>
            ))}
          </div>
        )}
      </div>
    </section>
  );
}
