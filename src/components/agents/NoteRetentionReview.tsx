import { useT } from "../../lib/i18n";
import type { Retention } from "../../lib/orchestration/noteRetention";

export function NoteRetentionReview({ retention, time, undo }: {
  retention: Retention;
  time: (ms: number) => string;
  undo: boolean;
}) {
  const t = useT();
  const { entries, bytes, nextCount, nextBytes, evicted } = retention;
  return <section className="space-y-2 break-words" data-testid="fleet-note-history-plan">
    <h4 className="font-semibold">{t("orchestration.noteHistoryStored", { count: entries.length, bytes })}</h4>
    {entries.length > 0 && <ol className="space-y-2 break-all select-text" data-testid="fleet-note-history-list">
      {entries.map((entry, i) => <li key={entry.versionId}>
        {t("orchestration.noteHistoryItem", {
          position: i + 1, id: entry.versionId, time: time(entry.authorizedAtMs), bytes: entry.bytes,
        })}
      </li>)}
    </ol>}
    {undo && <p data-testid="fleet-note-history-target" className="break-all select-text">
      {t("orchestration.noteHistoryTarget", { id: entries[0].versionId })}
    </p>}
    <p data-testid="fleet-note-history-counts">
      {t("orchestration.noteHistoryAfter", { count: nextCount, bytes: nextBytes })}
    </p>
    {evicted > 0 && <p className="text-ui-warning" role="status" data-testid="fleet-note-history-evicted">
      {t("orchestration.noteHistoryEvicted", { count: evicted })}
    </p>}
  </section>;
}
