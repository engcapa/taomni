import { useEffect } from "react";
import { useT } from "../../lib/i18n";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";
import {
  submitBrowserCloseDecision,
  useBrowserClosePromptStore,
  type BrowserClosePromptError,
  type BrowserClosePromptState,
} from "../../lib/browser/closeCoordinator";

function promptTitle(intent: BrowserClosePromptState["intent"], t: ReturnType<typeof useT>): string {
  if (intent === "transfer") return t("browser.closePrompt.titleTransfer");
  if (intent === "exit") return t("browser.closePrompt.titleExit");
  return t("browser.closePrompt.titleClose");
}

function promptErrorText(error: BrowserClosePromptError, t: ReturnType<typeof useT>): string {
  switch (error.kind) {
    case "conflict": return t("browser.closePrompt.conflictFailed");
    case "save": return t("browser.closePrompt.saveFailed");
    case "readOnly": return t("browser.closePrompt.readOnlyGeneric");
    default: return t("browser.closePrompt.unavailable");
  }
}

/**
 * Shared save/discard/cancel prompt for closing, moving or exiting with dirty
 * local HTML source (review R02/R05). Initial focus stays on the safe Cancel
 * action; Escape cancels; save/conflict errors stay inline and keep the dialog
 * open so the draft is never lost.
 */
export function BrowserCloseDialog() {
  const t = useT();
  const prompt = useBrowserClosePromptStore();
  // If the surface unmounts while a prompt is open (mode switch, window
  // close, release), cancel the pending batch instead of leaving the
  // coordinator waiting for a decision that can no longer arrive.
  useEffect(() => () => {
    if (useBrowserClosePromptStore.getState().active) submitBrowserCloseDecision("cancel");
  }, []);
  if (!prompt.active || prompt.entries.length === 0) return null;
  const entry = prompt.entries[prompt.index] ?? prompt.entries[0];
  const total = prompt.entries.length;
  const busy = prompt.pending !== null;
  const errorText = prompt.error ? promptErrorText(prompt.error, t) : null;
  return (
    <Modal
      key={`${prompt.operationId}:${prompt.index}:${prompt.intent}`}
      title={promptTitle(prompt.intent, t)}
      testId="browser-close-dialog"
      initialFocus='[data-testid="browser-close-cancel"]'
      returnFocus={prompt.returnFocus}
      onCancel={() => submitBrowserCloseDecision("cancel")}
      footer={<>
        <Button
          variant="danger"
          data-testid="browser-close-discard"
          data-busy={prompt.pending === "discard" || undefined}
          disabled={busy}
          busy={prompt.pending === "discard"}
          onClick={() => submitBrowserCloseDecision("discard")}
        >
          {t("browser.closePrompt.discard")}
        </Button>
        <Button
          data-testid="browser-close-cancel"
          busy={prompt.pending === "cancel"}
          disabled={busy}
          onClick={() => submitBrowserCloseDecision("cancel")}
        >
          {prompt.pending === "cancel" ? t("browser.closePrompt.cancelling") : t("browser.closePrompt.cancel")}
        </Button>
        <Button
          variant="primary"
          data-testid="browser-close-save"
          data-busy={prompt.pending === "save" || undefined}
          disabled={busy || entry.readOnly}
          busy={prompt.pending === "save"}
          onClick={() => submitBrowserCloseDecision("save")}
        >
          {prompt.pending === "save" ? t("browser.closePrompt.saving") : t("browser.closePrompt.save")}
        </Button>
      </>}
    >
      <div
        data-testid="browser-close-meta"
        data-intent={prompt.intent}
        data-index={prompt.index}
        data-total={total}
      >
        <p>{total > 1 ? t("browser.closePrompt.bodyMulti", { count: total }) : t("browser.closePrompt.body")}</p>
        <p>
          <span>{t("browser.closePrompt.pathLabel")}: </span>
          <code data-testid="browser-close-path">{entry.path}</code>
        </p>
        <p data-testid="browser-close-progress">{t("browser.closePrompt.progress", { index: prompt.index + 1, total })}</p>
        {entry.readOnly && (
          <p data-testid="browser-close-readonly">
            {entry.readOnlyReason
              ? t("browser.closePrompt.readOnly", { reason: entry.readOnlyReason })
              : t("browser.closePrompt.readOnlyGeneric")}
          </p>
        )}
        {entry.conflict && <p data-testid="browser-close-conflict">{t("browser.closePrompt.conflict")}</p>}
        {prompt.error && errorText && (
          <p role="alert" data-testid="browser-close-error">
            {errorText}
            {prompt.error.detail && (
              <span data-testid="browser-close-error-detail"> {prompt.error.detail}</span>
            )}
          </p>
        )}
      </div>
    </Modal>
  );
}
