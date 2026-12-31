import { useRef } from "react";
import { useT } from "../lib/i18n";
import type { LinkAction } from "../lib/webLinks/client";
import { Button } from "./ui/Button";
import { Modal } from "./ui/Modal";

export interface WebLinkDialogOptions {
  href: string;
  pluginUnavailable: boolean;
  browserReady?: boolean;
  warning: boolean;
  origin: Document;
  signal: AbortSignal;
  expires: number;
}

export function WebLinkDialog({
  href, pluginUnavailable, browserReady, warning, origin, signal, expires, resolve,
}: WebLinkDialogOptions & { resolve: (decision: LinkAction) => void }) {
  const t = useT();
  const settled = useRef(false);
  const finish = (action: LinkAction) => {
    if (settled.current) return;
    settled.current = true;
    resolve(signal.aborted || Date.now() >= expires ? "cancel" : action);
  };
  if (signal.aborted || Date.now() >= expires) return null;
  return <Modal title={t("webLinks.title")} testId="web-link-dialog" portalHost={origin.body}
    initialFocus='[data-testid="web-link-dialog-cancel"]' onCancel={() => finish("cancel")}
    footer={<>
      <Button data-testid="web-link-dialog-cancel" onClick={() => finish("cancel")}>{t("common.cancel")}</Button>
      <Button data-testid="web-link-dialog-copy" onClick={() => finish("copy")}>{t("webLinks.copy")}</Button>
      {browserReady && <Button data-testid="web-link-dialog-plugin" onClick={() => finish("plugin")}>
        {t("webLinks.plugin")}
      </Button>}
      <Button data-testid="web-link-dialog-confirm" variant="primary" onClick={() => finish("system")}>
        {t("webLinks.openSystem")}
      </Button>
    </>}>
    <div className="space-y-3">
      <bdi data-testid="web-link-dialog-url" dir="ltr" className="block break-all rounded border border-theme-border p-2 font-mono">
        {href}
      </bdi>
      <p>{t("webLinks.systemHint")}</p>
      {warning && <p className="text-ui-warning" role="status">{t("webLinks.warning")}</p>}
      {pluginUnavailable && <div className="space-y-1">
        <p role="status" data-testid="web-link-dialog-unavailable">{t("webLinks.unavailable")}</p>
        <Button data-testid="web-link-dialog-manage" variant="link" onClick={() => finish("manage")}>
          {t("webLinks.manage")}
        </Button>
      </div>}
    </div>
  </Modal>;
}
