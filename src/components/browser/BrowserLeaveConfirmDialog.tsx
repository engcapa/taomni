import { useEffect } from "react";
import { useT } from "../../lib/i18n";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";
import { submitBrowserLeaveDecision, useBrowserLeavePromptStore } from "../../lib/browser/closeCoordinator";

/**
 * Platform leave / reload-impact confirmation for destructive browser closes
 * and non-live transfers (review R02/R05). Cancel/Keep-here is the initial
 * focus; Escape cancels; confirm lists affected page sources when Core
 * reported them.
 */
export function BrowserLeaveConfirmDialog() {
  const t = useT();
  const prompt = useBrowserLeavePromptStore();
  // Surface unmount cancels any pending confirmation instead of leaving the
  // coordinator waiting forever.
  useEffect(() => () => {
    if (useBrowserLeavePromptStore.getState().active) submitBrowserLeaveDecision(false);
  }, []);
  const request = prompt.request;
  if (!prompt.active || !request) return null;
  const transfer = request.intent === "transfer";
  const switching = request.intent === "switch";
  const mode = switching ? request.destinationMode : undefined;
  const label = mode === "app" ? t("browserSettings.networkApp") : mode === "custom"
    ? t("browserSettings.networkCustom") : mode === "none" ? t("browserSettings.networkNone") : null;
  const generic = request.generic || (!request.platformLeaveSupported && request.leave.length === 0);
  const title = transfer
    ? t("browser.closePrompt.leaveTransferTitle")
    : switching
      ? t("browser.closePrompt.leaveSwitchTitle")
      : t("browser.closePrompt.leaveTitle");
  const body = transfer
    ? t("browser.closePrompt.leaveTransferBody")
    : switching
      ? t("browser.closePrompt.leaveSwitchBody")
      : t("browser.closePrompt.leaveBody");
  return (
    <Modal
      key={`${prompt.presentation}:${request.intent}:${request.leave.map((item) => item.tabId).join(",")}:${request.reloadCount}:${generic}`}
      title={title}
      testId="browser-leave-dialog"
      initialFocus='[data-testid="browser-leave-cancel"]'
      onCancel={() => submitBrowserLeaveDecision(false, request)}
      footer={<>
        <Button data-testid="browser-leave-cancel" onClick={() => submitBrowserLeaveDecision(false, request)}>
          {transfer ? t("browser.transferStay") : switching ? t("browser.closePrompt.cancel") : t("browser.closePrompt.cancel")}
        </Button>
        <Button variant="primary" data-testid="browser-leave-confirm" data-presentation={prompt.presentation || undefined} onClick={() => submitBrowserLeaveDecision(true, request)}>
          {transfer
            ? t("browser.transferReload")
            : switching
              ? t("browser.closePrompt.leaveSwitchConfirm")
              : t("browser.closePrompt.leaveConfirm")}
        </Button>
      </>}
    >
      <div
        data-testid="browser-leave-meta"
        data-intent={request.intent}
        data-presentation={prompt.presentation || undefined}
        data-generic={generic || undefined}
        data-reload-count={request.reloadCount || undefined}
      >
        <p>{body}</p>
        {label && <p data-testid="browser-leave-route-mode" data-mode={mode}>
          {t("browser.closePrompt.leaveSwitchDestination", { mode: label })}
        </p>}
        {generic && <p data-testid="browser-leave-generic">{t("browser.closePrompt.leaveGeneric")}</p>}
        {request.leave.length > 0 && (
          <div data-testid="browser-leave-sources">
            <p>{t("browser.closePrompt.leaveSourcesLabel")}</p>
            <ul>
              {request.leave.map((item) => (
                <li key={item.tabId} data-testid="browser-leave-source" data-tab-id={item.tabId}>{item.source||t("browser.identityBackgroundPage")}</li>
              ))}
            </ul>
          </div>
        )}
        {request.reloadCount > 0 && (
          <p data-testid="browser-leave-reload-count">
            {t("browser.closePrompt.leaveReloadCount", { count: request.reloadCount })}
          </p>
        )}
      </div>
    </Modal>
  );
}
