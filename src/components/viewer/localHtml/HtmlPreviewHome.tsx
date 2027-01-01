import { FileCode2, FolderOpen } from "lucide-react";
import { useRef, useState } from "react";
import { useT } from "../../../lib/i18n";
import { selectFilePath } from "../../../lib/ipc/files";
import { openOfflineHtml } from "../../../lib/openFile/offlineHtml";
import { documentPathKey } from "../../../lib/openFile/pathIdentity";
import { useRecentFilesStore } from "../../../stores/app/recentFiles";
import { Button } from "../../ui/Button";
import { LocalHtmlPendingPanel } from "./LocalHtmlPendingPanel";
import "./offlineHtml.css";
import "./localHtml.css";

export function HtmlPreviewHome({ beginSelection, onOpened }: {
  beginSelection: () => AbortSignal;
  onOpened: (id: string) => void;
}) {
  const t = useT();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const operation = useRef(false);

  async function pick() {
    if (operation.current) return;
    const signal = beginSelection();
    operation.current = true;
    setBusy(true);
    setError("");
    try {
      const path = await selectFilePath();
      if (!path || signal.aborted) return;
      if (!/\.html?$/i.test(path)) {
        setError(t("html.unsupportedType"));
        return;
      }
      const result = await openOfflineHtml({
        path, source: "local", documentKey: documentPathKey(path), signal,
      });
      if (signal.aborted) return;
      if (result.kind === "failed") setError(t("html.openFailed"));
      if (result.kind === "opened" || result.kind === "reused") {
        useRecentFilesStore.getState().recordRecent(result.path);
        if (result.ownerId && !result.elsewhere) onOpened(result.ownerId);
      }
    } catch {
      if (!signal.aborted) setError(t("html.openFailed"));
    } finally {
      operation.current = false;
      setBusy(false);
    }
  }

  return (
    <section className="html-doc-pending" data-testid="html-preview-home">
      <FileCode2 aria-hidden="true" className="size-5" />
      <h2>{t("html.workspaceTitle")}</h2>
      <p className="text-ui-small text-[var(--taomni-text-muted)]">{t("html.offlineDescription")}</p>
      <Button variant="primary" data-testid="html-open-file" busy={busy} disabled={busy} onClick={() => void pick()}>
        <FolderOpen className="size-3.5" aria-hidden="true" />{t("html.openFile")}
      </Button>
      {error && <div role="alert" className="html-doc-error">{error}</div>}
      <LocalHtmlPendingPanel beginSelection={beginSelection} onOpened={onOpened} />
    </section>
  );
}
