import { useLayoutEffect, useRef, useState } from "react";
import { Button } from "../../ui/Button";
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
  const operation = useRef<AbortController | null>(null);
  const [busy, setBusy] = useState<"open" | "relocate" | "remove" | null>(null);
  const [error, setError] = useState<OpenFailure | null>(null);
  const missing = error?.code === "NOT_FOUND";

  useLayoutEffect(() => {
    setBusy(null);
    setError(null);
    return () => {
      operation.current?.abort();
      operation.current = null;
    };
  }, [active, tab.id, tab.navId, local?.documentGeneration, path, source, readOnlyReason]);

  const run = async (action: "open" | "relocate" | "remove") => {
    if (!active || operation.current) return;
    const controller = new AbortController();
    operation.current = controller;
    const { signal } = controller;
    setBusy(action);
    if (action !== "relocate") setError(null);
    try {
      if (action === "remove") {
        await applyBrowserAction({ type: "close", tabId: tab.id });
        return;
      }
      const targetPath = action === "relocate" ? await selectFilePath(path) : path;
      if (signal.aborted || !targetPath) return;
      setError(null);
      const outcome = await reopenLocalHtmlTab({ tabId: tab.id, path: targetPath, source, readOnlyReason, signal });
      if (!signal.aborted && outcome.kind === "failed") {
        setError({ code: outcome.code, detail: outcome.detail, retryable: outcome.retryable });
      }
    } catch (cause) {
      if (!signal.aborted) {
        setError({ code: "UNAVAILABLE", detail: cause instanceof Error ? cause.message : String(cause), retryable: true });
      }
    } finally {
      if (operation.current === controller) {
        operation.current = null;
        setBusy(null);
      }
    }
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
          <Button type="button" className="fv-button" data-testid="html-needs-open-open" busy={busy === "open"} disabled={!!busy || !path} onClick={() => void run("open")}>
            <ShieldAlert />{t("html.restoreOpen")}
          </Button>
        )}
        <Button type="button" className="fv-button" data-testid="html-needs-open-relocate" busy={busy === "relocate"} disabled={!!busy} onClick={() => void run("relocate")}>
          <FolderOpen />{t("html.relocate")}
        </Button>
        <Button type="button" className="fv-button" data-testid="html-needs-open-explorer" disabled={!path} onClick={showInExplorer}>
          <FolderOpen />{t("html.openInExplorer")}
        </Button>
        <Button type="button" className="fv-button" data-testid="html-needs-open-system" disabled={!path} onClick={systemOpen}>
          <ExternalLink />{t("html.systemApp")}
        </Button>
        {error?.retryable && !missing && (
          <Button type="button" className="fv-button" data-testid="html-needs-open-retry" busy={busy === "open"} disabled={!!busy} onClick={() => void run("open")}>
            <RefreshCw />{t("html.retry")}
          </Button>
        )}
        <Button type="button" className="fv-button" data-testid="html-needs-open-remove" busy={busy === "remove"} disabled={!!busy} onClick={() => void run("remove")}>
          <X />{t("html.restoreRemove")}
        </Button>
      </div>
    </div>
  );
}
