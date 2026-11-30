import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal.tsx";

const { React } = globalThis.__taomniHost;

export function PdfProtection({ draft, label, active, source }) {
  const [request, setRequest] = React.useState(null);
  const unavailable = React.useId();
  const applyText = label("应用涂黑…", "Apply redactions…");
  const sanitizeText = label("清理文档…", "Sanitize document…");
  const isRedaction = request?.action === "redact";
  const pending = draft.protection.redact || draft.protection.sanitize;

  React.useEffect(() => {
    setRequest(null);
  }, [source, active]);

  function open(action, event) {
    if (draft.protection[action]) return;
    setRequest({ action, opener: event.currentTarget });
  }

  return <div className="taoffice-pdf-form-actions" role="group" aria-label={label("保护", "Protect")}>
    <Button data-testid="taoffice-pdf-redact-apply"
      disabled={!draft.canProtect || !draft.markCount || draft.saving}
      aria-disabled={draft.protection.redact || undefined}
      aria-describedby={unavailable} onClick={(event) => open("redact", event)}>{applyText}</Button>
    <Button data-testid="taoffice-pdf-sanitize"
      disabled={!draft.canProtect || draft.saving}
      aria-disabled={draft.protection.sanitize || undefined}
      aria-describedby={unavailable} onClick={(event) => open("sanitize", event)}>{sanitizeText}</Button>
    {draft.original && source.openRecovery && <Button data-testid="taoffice-document-open-backups"
      disabled={draft.saving} onClick={source.openRecovery}>
      {label("恢复上一版本…", "Restore previous version…")}
    </Button>}
    <span id={unavailable} role="status" data-testid="taoffice-pdf-protection-status">
      {pending ? label("保存 PDF 以执行保护操作。", "Save the PDF to apply the protection changes.")
        : !draft.canProtect ? label("涂黑和清理需要允许修改的原生 PDF 会话。", "Redaction and sanitization require an editable desktop PDF.")
          : !draft.markCount ? label("先标记需要涂黑的区域。", "Mark an area before applying redactions.") : ""}
    </span>
    {pending && <Button data-testid="taoffice-pdf-protection-undo" disabled={draft.saving} onClick={draft.cancelProtection}>
      {label("撤销待保存操作", "Undo pending protection")}
    </Button>}
    {active && request && <Modal testId="taoffice-pdf-protection-dialog"
      title={isRedaction ? label("应用永久涂黑", "Apply permanent redactions") : label("清理文档", "Sanitize document")}
      returnFocus={request.opener} initialFocus='[data-testid="taoffice-pdf-protection-cancel"]'
      onCancel={() => setRequest(null)} footer={<>
        <Button data-testid="taoffice-pdf-protection-cancel" onClick={() => setRequest(null)}>{label("取消", "Cancel")}</Button>
        <Button data-testid="taoffice-pdf-protection-confirm" variant="danger" onClick={() => {
          draft.requestProtection(request.action);
          setRequest(null);
        }}>{isRedaction ? label("应用涂黑", "Apply redactions") : label("执行清理", "Sanitize document")}</Button>
      </>}>
      <p>{isRedaction
        ? label("保存后将从 PDF 中移除已标记区域的内容与旧修订。", "Saving removes content in marked areas and prior revisions from the PDF.")
        : label("保存后将移除元数据、隐藏内容、链接、脚本、附件和旧修订。", "Saving removes metadata, hidden content, links, scripts, attachments and prior revisions.")}</p>
      {draft.original && <p>{label("本机原件备份仍含操作前的内容。", "The local original backup retains the content before this change.")}</p>}
    </Modal>}
  </div>;
}
