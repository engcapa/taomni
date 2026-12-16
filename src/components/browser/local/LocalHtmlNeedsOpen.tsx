import { useState } from "react";
import { FileQuestion, FolderOpen, RefreshCw, ShieldAlert, ExternalLink, X } from "lucide-react";
import type { BrowserTab } from "../../../lib/ipc/browser";
import { useT } from "../../../lib/i18n";
import { reopenLocalHtmlTab } from "../../../lib/browser/openLocalHtml";
import { applyBrowserAction } from "../../../stores/browserStore";
import { selectFilePath } from "../../../lib/ipc/files";
import { openExplorer } from "../../../lib/explorer/openExplorer";
import { parentPath, sftpOpenPath } from "../../../lib/sftp";

export interface LocalHtmlNeedsOpenProps {
  tab: BrowserTab;
  active: boolean;
}

interface OpenFailure {
  code: string;
  detail: string;
  retryable: boolean;
}

/**
 * Restart/transfer landing card for a local HTML tab that has not been
 * re-authorised yet. Nothing is granted or executed until the user explicitly
 * opens the file; a missing or rejected file can be relocated or removed.
 */
export function LocalHtmlNeedsOpen({ tab, active }: LocalHtmlNeedsOpenProps) {
  const t = useT();
  const local = tab.local;
  const path = local?.path ?? "";
  const readOnlyReason = local?.readOnlyReason;
  const source = local?.source ?? "local";
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<OpenFailure | null>(null);
  const missing = error?.code === "NOT_FOUND";

  const open = async (targetPath = path) => {
    if (busy || !targetPath) return;
    setBusy(true);
    setError(null);
    try {
      const outcome = await reopenLocalHtmlTab({ tabId: tab.id, path: targetPath, source, readOnlyReason });
      if (outcome.kind === "failed") setError({ code: outcome.code, detail: outcome.detail, retryable: outcome.retryable });
    } catch (cause) {
      setError({ code: "UNAVAILABLE", detail: cause instanceof Error ? cause.message : String(cause), retryable: true });
    } finally {
      setBusy(false);
    }
  };
  const removeTab = async () => {
    if (busy) return;
    setBusy(true);
    try { await applyBrowserAction({ type: "close", tabId: tab.id }); }
    catch (cause) { setError({ code: "UNAVAILABLE", detail: cause instanceof Error ? cause.message : String(cause), retryable: true }); }
    finally { setBusy(false); }
  };
  const relocate = async () => {
    let picked: string | null = null;
    try { picked = await selectFilePath(path); } catch { picked = null; }
    if (picked) await open(picked);
  };
  const showInExplorer = () => { void openExplorer(parentPath(path)).catch(() => undefined); };
  const systemOpen = () => { void sftpOpenPath(path).catch((cause) => setError({ code: "UNAVAILABLE", detail: cause instanceof Error ? cause.message : String(cause), retryable: false })); };

  return (
    <div className="html-needs-open" data-testid="html-needs-open" data-active={active}>
      <FileQuestion aria-hidden="true" className="size-6" />
      <h3>{missing ? t("html.missingTitle") : t("html.restoreCardTitle")}</h3>
      <p>{missing ? t("html.missingBody") : t("html.restoreCardBody")}</p>
      <div className="html-needs-open-path" data-testid="html-needs-open-path" title={path} dir="auto">{path}</div>
      {readOnlyReason && <p className="html-needs-open-reason" data-testid="html-needs-open-readonly">{t("html.readOnlyReason", { reason: readOnlyReason })}</p>}
      {error && (
        <>
          <p className="html-needs-open-error" role="alert" data-testid="html-needs-open-error">{error.detail}</p>
          {missing && <p className="html-needs-open-reason" data-testid="html-needs-open-missing">{t("html.restoreMissing")}</p>}
        </>
      )}
      <div className="html-needs-open-actions">
        {!missing && (
          <button type="button" className="fv-button" data-testid="html-needs-open-open" disabled={busy || !path} onClick={() => void open()}>
            <ShieldAlert />{busy ? t("html.loading") : t("html.restoreOpen")}
          </button>
        )}
        <button type="button" className="fv-button" data-testid="html-needs-open-relocate" disabled={busy} onClick={() => void relocate()}>
          <FolderOpen />{t("html.relocate")}
        </button>
        <button type="button" className="fv-button" data-testid="html-needs-open-explorer" disabled={!path} onClick={showInExplorer}>
          <FolderOpen />{t("html.openInExplorer")}
        </button>
        <button type="button" className="fv-button" data-testid="html-needs-open-system" disabled={!path} onClick={systemOpen}>
          <ExternalLink />{t("html.systemApp")}
        </button>
        {error?.retryable && !missing && (
          <button type="button" className="fv-button" data-testid="html-needs-open-retry" disabled={busy} onClick={() => void open()}>
            <RefreshCw />{t("html.retry")}
          </button>
        )}
        <button type="button" className="fv-button" data-testid="html-needs-open-remove" disabled={busy} onClick={() => void removeTab()}>
          <X />{t("html.restoreRemove")}
        </button>
      </div>
    </div>
  );
}
