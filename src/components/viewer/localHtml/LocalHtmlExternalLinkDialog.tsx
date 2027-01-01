import { ExternalLink } from "lucide-react";
import { Button } from "../../ui/Button";
import { Modal } from "../../ui/Modal";
import { useT } from "../../../lib/i18n";

/** A frame proposes an untrusted URL. Only the parent can confirm sending
 * it to the system browser. Cancel owns the initial focus. */
export function LocalHtmlExternalLinkDialog({ href, busy = false, error, retryable = true, onCancel, onConfirm, onRetry }: {
  href: string;
  busy?: boolean;
  error?: string;
  retryable?: boolean;
  onCancel: () => void;
  onConfirm: () => void;
  onRetry?: () => void;
}) {
  const t = useT();
  let origin = "";
  try { origin = new URL(href).origin; } catch { origin = ""; }
  return (
    <Modal
      title={t("html.externalDialogTitle")}
      testId="html-external-dialog"
      initialFocus='[data-testid="html-external-cancel"]'
      onCancel={onCancel}
      footer={<>
        <Button data-testid="html-external-cancel" onClick={onCancel}>{t("html.externalCancel")}</Button>
        {error && retryable && onRetry
          ? <Button data-testid="html-external-retry" onClick={onRetry} disabled={busy}>{t("html.retry")}</Button>
          : null}
        <Button variant="primary" data-testid="html-external-open" busy={busy} onClick={onConfirm}>
          <ExternalLink aria-hidden="true" className="mr-1 size-4" />{t("html.externalConfirm")}
        </Button>
      </>}
    >
      <p>{t("html.externalDialogBody")}</p>
      <div className="html-external-target">
        <p><strong>{t("html.externalOrigin")}</strong><br />
          <bdi data-testid="html-external-origin" dir="ltr">{origin}</bdi>
        </p>
        <p className="html-external-url" data-testid="html-external-url" dir="ltr">{href}</p>
      </div>
      <p className="html-external-choice">{t("html.externalOpenWith")} · {t("html.externalTargetSystem")}</p>
      {error && <p className="html-external-error" role="alert" data-testid="html-external-error">{error}</p>}
    </Modal>
  );
}
