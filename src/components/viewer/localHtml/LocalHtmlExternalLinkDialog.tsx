import { useEffect, useState } from "react";
import { ExternalLink } from "lucide-react";
import { Button } from "../../ui/Button";
import { Modal } from "../../ui/Modal";
import { useT } from "../../../lib/i18n";

/**
 * Parent-window confirmation for an external link requested by a local HTML
 * page. Page scripts know the frame token, so the request is untrusted: the
 * dialog shows the real destination, the committed default opening target and
 * one single-use override. Initial focus is Cancel; cancelling never opens.
 */
export function LocalHtmlExternalLinkDialog({ href, defaultTarget, allowInternal = false, busy = false, error, retryable = true, onCancel, onConfirm, onRetry }: {
  href: string;
  defaultTarget: "internal" | "system";
  allowInternal?: boolean;
  busy?: boolean;
  error?: string;
  retryable?: boolean;
  onCancel: () => void;
  onConfirm: (target: "internal" | "system") => void;
  onRetry?: () => void;
}) {
  const t = useT();
  const [target, setTarget] = useState<"internal" | "system">(defaultTarget);
  useEffect(() => { setTarget(defaultTarget); }, [defaultTarget, href]);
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
        <Button variant="primary" data-testid="html-external-open" busy={busy} onClick={() => onConfirm(allowInternal ? target : "system")}>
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
      {allowInternal ? (
        <fieldset className="html-external-choice">
          <legend>{t("html.externalOpenWith")}</legend>
          <label>
            <input
              type="radio" name="html-external-target" value="internal" data-testid="html-external-target-internal"
              checked={target === "internal"} onChange={() => setTarget("internal")} disabled={busy}
            />
            <span>{t("html.externalTargetInternal")}{defaultTarget === "internal" ? ` · ${t("html.externalDefaultTag")}` : ""}</span>
          </label>
          <label>
            <input
              type="radio" name="html-external-target" value="system" data-testid="html-external-target-system"
              checked={target === "system"} onChange={() => setTarget("system")} disabled={busy}
            />
            <span>{t("html.externalTargetSystem")}{defaultTarget === "system" ? ` · ${t("html.externalDefaultTag")}` : ""}</span>
          </label>
        </fieldset>
      ) : (
        <p className="html-external-choice">{t("html.externalOpenWith")} · {t("html.externalTargetSystem")}</p>
      )}
      {error && <p className="html-external-error" role="alert" data-testid="html-external-error">{error}</p>}
    </Modal>
  );
}
