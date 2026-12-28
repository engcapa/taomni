import { Trash2, X } from "lucide-react";
import { useT } from "../../../lib/i18n";
import type { LocalHtmlConsoleEntry } from "../../../lib/openFile/localHtmlTransferState";

export function LocalHtmlConsole({ entries, onClear, onClose }: {
  entries: readonly LocalHtmlConsoleEntry[];
  onClear: () => void;
  onClose: () => void;
}) {
  const t = useT();
  return (
    <section className="html-console" data-testid="html-console" aria-label={t("html.console")}>
      <div className="html-console-header">
        <strong>{t("html.console")}</strong>
        <span className="html-console-count" data-testid="html-console-count">{entries.length}</span>
        <span className="fv-spacer" />
        <button type="button" className="fv-icon-button" data-testid="html-console-clear" title={t("html.consoleClear")} aria-label={t("html.consoleClear")} onClick={onClear}><Trash2 /></button>
        <button type="button" className="fv-icon-button" data-testid="html-console-close" title={t("html.consoleClose")} aria-label={t("html.consoleClose")} onClick={onClose}><X /></button>
      </div>
      <div className="html-console-lines" role="log" aria-live="polite">
        {entries.length
          ? entries.map((entry) => <div key={entry.id} className={`html-console-entry level-${entry.level}`} data-level={entry.level}>{entry.message}</div>)
          : <div className="html-console-empty">{t("html.consoleEmpty")}</div>}
      </div>
    </section>
  );
}
