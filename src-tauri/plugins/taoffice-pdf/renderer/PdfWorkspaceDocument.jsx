import { CircleAlert } from "lucide-react";
import { WorkspaceFileSlot } from "../../../crates/taomni-plugin-api/frontend/ui/WorkspaceFileSlot.js";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { DocumentSaveConflict } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentSaveConflict.jsx";
import { PdfPasswordDialog } from "./PdfPasswordDialog.jsx";
import { pdfWorkspace } from "./pdfWorkspace.js";

const { React, i18n } = globalThis.__taomniHost;

function PdfNotice({ kind, title, detail, retry, retryLabel, dismiss, label }) {
  const [copied, setCopied] = React.useState(null);
  return <div className="fv-banner" data-testid="taoffice-pdf-notice" data-kind={kind}
    style={{ display: "flex", alignItems: "center", flexWrap: "wrap", gap: "0.5em",
      color: "var(--taomni-danger-text)", background: "var(--taomni-danger-bg)" }}>
    <CircleAlert size={16} aria-hidden="true" />
    <span role="alert">{title} {detail}</span>
    {retry && <Button data-testid="taoffice-pdf-retry-action" onClick={retry}>{retryLabel}</Button>}
    <Button variant="ghost" data-testid="taoffice-pdf-copy-error" onClick={async () => {
      try {
        await navigator.clipboard.writeText(`${title} ${detail}`);
        setCopied({ detail, success: true });
      } catch {
        setCopied({ detail, success: false });
      }
    }}>{label("复制错误详情", "Copy error details")}</Button>
    {dismiss && <Button variant="ghost" data-testid="taoffice-pdf-dismiss-error" onClick={dismiss}>
      {label("关闭提示", "Dismiss")}
    </Button>}
    {copied?.detail === detail && <span role="status">{copied.success
      ? label("已复制错误详情。", "Error details copied.")
      : label("无法访问剪贴板。可以选中上方的错误详情复制。", "Clipboard unavailable. Select the error message to copy it.")}</span>}
  </div>;
}

export function PdfWorkspaceDocument({
  pdfSurface,
  document: source,
  active = true,
  recoveryOpen = false,
  workspaceDocuments,
  onExportBusyChange,
  onUnlockedChange,
}) {
  const locale = (i18n.useDocumentLocale ?? (() => i18n.useLocale().locale))();
  const languages = i18n.useDocumentLanguages?.() ?? locale;
  const label = (chinese, english) => locale === "zh-CN" ? chinese : english;
  const handle = React.useRef(null);
  const wasLockedRef = React.useRef(false);
  const [unlockButton, setUnlockButton] = React.useState(null);
  const [passwordDismissed, dismissPassword] = React.useState(false);
  const [{
    phase, message, openError, draftError, saveError, exportError, exporting, exportStatus,
    saveConflict, runtimeError, activationError, passwordRejected,
  }, setStatus] = React.useState({ phase: "opening" });
  React.useEffect(() => {
    setStatus({ phase: "opening" });
    dismissPassword(false);
    wasLockedRef.current = false;
    const entry = pdfWorkspace(pdfSurface).attach(source, (status) => setStatus((previous) => ({ ...previous, ...status })));
    handle.current = entry;
    return () => { entry.close(); handle.current = null; };
  }, [pdfSurface, source]);
  React.useEffect(() => {
    onExportBusyChange?.(Boolean(exporting));
    return () => onExportBusyChange?.(false);
  }, [exporting, onExportBusyChange]);
  React.useEffect(() => {
    if (phase === "locked") {
      wasLockedRef.current = true;
    } else if (wasLockedRef.current && phase === "ready") {
      onUnlockedChange?.(true);
    }
  }, [phase, onUnlockedChange]);
  React.useEffect(() => { handle.current?.language(languages); }, [languages, pdfSurface, source]);
  React.useEffect(() => { handle.current?.select(active); }, [active, pdfSurface, source]);
  React.useEffect(() => { handle.current?.documents(workspaceDocuments ?? []); }, [workspaceDocuments, pdfSurface, source]);
  const dismiss = (kind) => {
    if (active) pdfSurface.querySelector("section:not([inert]) iframe")?.focus({ preventScroll: true });
    setStatus((previous) => ({ ...previous, [kind]: "" }));
  };
  return <div className="pdf-workspace-document">
    <WorkspaceFileSlot embedded />
    {phase === "opening" && <span role="status">{label("正在打开…", "Opening…")}</span>}
    {phase === "locked" && <>
      <Button ref={setUnlockButton} data-testid="taoffice-pdf-password-open" onClick={() => dismissPassword(false)}>
        {label("输入密码…", "Enter password…")}
      </Button>
      {active && !recoveryOpen && !passwordDismissed && unlockButton && <PdfPasswordDialog name={source.name} label={label}
        rejected={passwordRejected} returnFocus={unlockButton}
        unlock={(password) => handle.current?.unlock(password)} onCancel={() => dismissPassword(true)} />}
    </>}
    {openError && <p role="alert">{openError}</p>}
    {draftError && <p role="status" className="text-ui-danger px-2 py-1">
      {label("未能自动保留草稿。", "Could not keep the recovery draft automatically.")} {draftError}
    </p>}
    {phase === "failed" && <PdfNotice kind="open" label={label} detail={message}
      title={label("无法打开 PDF。", "Could not open the PDF.")}
      retry={() => handle.current?.retryOpen()} retryLabel={label("重新打开", "Retry opening")} />}
    {activationError && <PdfNotice kind="activate" label={label} detail={activationError}
      title={label("无法切换到此 PDF。", "Could not switch to this PDF.")}
      retry={() => handle.current?.retryActivation()} retryLabel={label("重试切换", "Retry switching")} />}
    {saveError && <PdfNotice kind="save" label={label} detail={saveError}
      title={label("无法保存 PDF。", "Could not save the PDF.")}
      retry={() => void handle.current?.retrySave()} retryLabel={label("重试保存", "Retry saving")}
      dismiss={() => dismiss("saveError")} />}
    {exportError && <PdfNotice kind="export" label={label} detail={exportError}
      title={label("无法导出 PDF。", "Could not export the PDF.")}
      dismiss={() => dismiss("exportError")} />}
    {!exportError && exportStatus && (exporting || (exportStatus.completed > 0 && exportStatus.state !== "completed")) && (
      <div className="fv-banner" data-testid="taoffice-pdf-export-status" role="status">
        {exporting
          ? label(
            `正在导出 PDF（已完成 ${exportStatus.completed}/${exportStatus.total}）…`,
            `Exporting PDF (${exportStatus.completed}/${exportStatus.total} saved)…`,
          )
          : label(
            `已保留已导出的 ${exportStatus.completed}/${exportStatus.total} 个 PDF 文件。`,
            `Kept ${exportStatus.completed}/${exportStatus.total} exported PDF files.`,
          )}
      </div>
    )}
    {active && saveConflict && <DocumentSaveConflict label={label} source={source}
      returnFocus={saveConflict.returnFocus ?? pdfSurface.querySelector("iframe")}
      saveCopy={() => handle.current?.saveCopy()} saveError={saveError}
      onDismiss={() => setStatus((previous) => ({ ...previous, saveConflict: null }))} />}
    {runtimeError && <PdfNotice kind="runtime" label={label} detail={runtimeError}
      title={label("PDF 编辑器未能完成操作。", "The PDF editor could not complete the action.")}
      dismiss={() => dismiss("runtimeError")} />}
  </div>;
}
