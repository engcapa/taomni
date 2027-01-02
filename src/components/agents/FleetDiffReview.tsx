import type { KeyboardEvent } from "react";
import { Check, Eye, FileDiff, MessageSquarePlus, Send } from "lucide-react";
import { useT } from "../../lib/i18n";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import type { DiffAnnotation } from "../../stores/orchestrationStore";
import { Button } from "../ui/Button";
import { useDiffReanchor } from "./useDiffReanchor";
import { FleetOutdatedReview } from "./FleetOutdatedReview";
import { annotationSideKey, diffLine, type DiffSide } from "../../lib/orchestration/diffAnnotation";

interface FleetDiffReviewProps {
  task: OrchestrationTask;
  review: NonNullable<OrchestrationTask["review"]>;
  annotations: DiffAnnotation[];
  allTaskAnnotations: DiffAnnotation[];
  rangeMin: number;
  rangeMax: number;
  side: DiffSide;
  validRange: boolean;
  noteText: string;
  busyAction: string | null;
  connected: boolean;
  onSelectLine: (lineNum: number, shiftKey: boolean, side: DiffSide) => void;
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
  side,
  validRange,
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
  const visibleAnnotations = annotations.filter((a) => a.status !== "outdated");
  const repair = useDiffReanchor(task, review, connected && !busyAction);
  const dual = review.path !== "plan.json";

  return (
    <section
      data-testid="fleet-diff-review"
      className="rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)] overflow-hidden"
    >
      <fieldset disabled={repair.blocked || !!repair.editing} className="min-w-0">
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
        {dual && <div className="flex items-center px-2 border-b border-[var(--taomni-card-border)] text-[var(--taomni-text-muted)]">
          <span className="w-20 shrink-0 pr-2 text-right">{t("orchestration.diffBaseSide")}</span>
          <span className="w-20 shrink-0 pr-2 text-right">{t("orchestration.diffModifiedSide")}</span>
        </div>}
        {review.lines.map((row, idx) => {
          const base = diffLine(review, row, "base");
          const modified = diffLine(review, row, "modified");
          const selected = side === "base" ? base : modified;
          const inSel = selected !== null && selected >= rangeMin && selected <= rangeMax;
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
              {dual && <DiffLineNumber side="base" line={base} selected={side === "base" && inSel}
                dual={dual} onSelectLine={onSelectLine} />}
              <DiffLineNumber side="modified" line={modified} selected={side === "modified" && inSel}
                dual={dual} onSelectLine={onSelectLine} />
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
          <span data-testid="fleet-diff-range" className="font-mono text-ui-small text-[var(--taomni-text-muted)]">
            {dual && <>{t(annotationSideKey(side))} · </>}L{rangeMin}–L{rangeMax}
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
            disabled={!noteText.trim() || !validRange}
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
        {!validRange && <p role="status" className="text-ui-small text-[var(--taomni-text-muted)]">
          {t("orchestration.diffRangeUnavailable")}
        </p>}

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
                      {dual && <>{t(annotationSideKey(ann.side))} · </>}L{ann.startLine}–L{ann.endLine}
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
              </div>
            ))}
          </div>
        )}
      </div>
      </fieldset>
      <FleetOutdatedReview actions={repair} notes={outdatedAnnotations} review={review} resolveCurrent={onResolve} />
    </section>
  );
}

function DiffLineNumber({ side, line, selected, dual, onSelectLine }: {
  side: DiffSide;
  line: number | null;
  selected: boolean;
  dual: boolean;
  onSelectLine: FleetDiffReviewProps["onSelectLine"];
}) {
  const t = useT();
  const width = dual ? "w-20" : "w-10";
  const layout = `${width} min-h-6 shrink-0 select-none text-right pr-2 text-[var(--taomni-text-muted)]`;
  if (line === null) return <span className={layout} aria-hidden="true">—</span>;
  return <button type="button"
    data-testid={side === "base" ? `fleet-diff-base-line-${line}` : `fleet-diff-line-${line}`}
    aria-label={t(side === "base" ? "orchestration.diffBaseLine" : "orchestration.diffModifiedLine", { line })}
    aria-pressed={selected}
    onKeyDown={(event) => {
      if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229 || !event.shiftKey) return;
      if (event.key === "Enter" || event.key === " ") {
        event.preventDefault();
        onSelectLine(line, true, side);
      }
    }}
    onClick={(event) => onSelectLine(line, event.shiftKey, side)}
    className={`${layout} hover:text-[var(--taomni-text)] ${selected ? "font-semibold" : ""}`}>
    {line}
  </button>;
}
