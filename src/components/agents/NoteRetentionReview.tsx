import { useT } from "../../lib/i18n";
import type { VersionMode } from "../../lib/orchestration/noteVersion";
import type { Retention } from "../../lib/orchestration/noteRetention";

import { Button } from "../ui/Button";

export function NoteRetentionReview({ retention, time, mode, pending, edited, onPreview }: {
  pending?: boolean;
  edited?: boolean;
  onPreview?: (side: "undo" | "redo", index: number) => void;
  retention: Retention;
  time: (ms: number) => string;
  mode: VersionMode;
}) {
  const t = useT();
  const { entries, bytes, nextCount, nextBytes, evicted, redo } = retention;
  const preview = (side: "undo" | "redo", index: number) => onPreview && (
    <div className="mt-1">
      <Button data-testid={`fleet-note-retained-${side}-${index}`} disabled={pending || edited}
        onClick={() => onPreview(side, index)}>
        {t(side === "undo" ? "orchestration.noteRetainedReadUndo" : "orchestration.noteRetainedReadRedo",
          { position: index + 1 })}
      </Button>
    </div>
  );
  return <section className="space-y-2 break-words" data-testid="fleet-note-history-plan">
    {onPreview && redo && entries.length + redo.entries.length > 0 && <p data-testid="fleet-note-retained-info">
      {t(edited ? "orchestration.noteRetainedEdited" : "orchestration.noteRetainedInfo")}
    </p>}
    <h4 className="font-semibold">{t("orchestration.noteHistoryStored", { count: entries.length, bytes })}</h4>
    {entries.length > 0 && <ol className="space-y-2 break-all select-text" data-testid="fleet-note-history-list">
      {entries.map((entry, i) => <li key={entry.versionId}>
        {t("orchestration.noteHistoryItem", {
          position: i + 1, id: entry.versionId, time: time(entry.authorizedAtMs), bytes: entry.bytes,
        })}
        {preview("undo", i)}
      </li>)}
    </ol>}
    {mode === "undo" && <p data-testid="fleet-note-history-target" className="break-all select-text">
      {t("orchestration.noteHistoryTarget", { id: entries[0].versionId })}
    </p>}
    <p data-testid="fleet-note-history-counts">
      {t(redo ? "orchestration.noteTimelinePrevious" : "orchestration.noteHistoryAfter", { count: nextCount, bytes: nextBytes })}
    </p>
    {evicted > 0 && <p className="text-ui-warning" role="status" data-testid="fleet-note-history-evicted">
      {t("orchestration.noteHistoryEvicted", { count: evicted })}
    </p>}
    {redo && <section className="space-y-2" data-testid="fleet-note-timeline-plan">
      <h4 className="font-semibold">{t("orchestration.noteTimelineLater", { count: redo.entries.length, bytes: redo.bytes })}</h4>
      {redo.entries.length > 0 && <ol className="space-y-2 break-all select-text" data-testid="fleet-note-timeline-list">
        {redo.entries.map((entry, i) => <li key={entry.versionId}>
          {t("orchestration.noteHistoryItem", {
            position: i + 1, id: entry.versionId, time: time(entry.authorizedAtMs), bytes: entry.bytes,
          })}
          {preview("redo", i)}
        </li>)}
      </ol>}
      {mode === "redo" && <p data-testid="fleet-note-timeline-target" className="break-all select-text">
        {t("orchestration.noteTimelineTarget", { id: redo.entries[0].versionId })}
      </p>}
      <p data-testid="fleet-note-timeline-counts">
        {t("orchestration.noteTimelineAfter", { count: redo.nextCount, bytes: redo.nextBytes })}
      </p>
      {redo.evicted > 0 && <p className="text-ui-warning" role="status" data-testid="fleet-note-timeline-evicted">
        {t(mode === "update" ? "orchestration.noteTimelineFork" : "orchestration.noteTimelineEvicted", { count: redo.evicted })}
      </p>}
    </section>}
  </section>;
}
