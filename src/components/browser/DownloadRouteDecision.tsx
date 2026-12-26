import { useState } from "react";
import { useT } from "../../lib/i18n";
import { applyBrowserAction, useBrowserStore } from "../../stores/browserStore";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";

export function DownloadRouteDecision() {
  const decision = useBrowserStore(s => s.snapshot?.decisions.find(d => ["route", "overwrite", "risk", "publish-target"].includes(d.kind)));
  const t = useT();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  if (!decision || decision.kind !== "route") return null;
  const answer = async (choice: "use-route" | "cancel") => {
    if (busy) return;
    setBusy(true); setFailed(false);
    try { await applyBrowserAction({type:"download.answer",decisionId:decision.decisionId,choice}); }
    catch { setFailed(true); } finally { setBusy(false); }
  };
  return <Modal title={t("browser.downloadRouteTitle")} testId="browser-download-route-dialog"
    initialFocus='[data-testid="browser-download-route-cancel"]' onCancel={() => { if (!busy) void answer("cancel"); }}
    footer={<>
      <Button data-testid="browser-download-route-allow" disabled={busy} onClick={() => void answer("use-route")}>{t("browser.downloadRouteApprove")}</Button>
      <Button data-testid="browser-download-route-cancel" variant="primary" disabled={busy} onClick={() => void answer("cancel")}>{t("browser.downloadOverwriteCancel")}</Button>
    </>}>
    <p>{t("browser.downloadRouteBody",{name:decision.fileName??""})}</p>
    <p><bdi dir="ltr">{decision.routeLabel}</bdi></p>
    {failed && <p role="alert">{t("browser.downloadAnswerFailed")}</p>}
  </Modal>;
}
