import { useMemo, useState } from "react";
import { AlertTriangle, ArrowLeft, Check, Copy, ExternalLink, Home, RefreshCw, Settings } from "lucide-react";
import { Button } from "../ui/Button";
import { useT } from "../../lib/i18n";
import { writeText } from "../../lib/clipboard";
import type { BrowserError, BrowserTab } from "../../lib/ipc/browser";
import { openSettingsSection } from "../../lib/settingsNavigation";
import { browserErrorHint, browserErrorText } from "./browserUi";

export interface BrowserErrorViewProps {
  tab: BrowserTab;
  /** False when the failure cannot be replayed as a fresh GET (POST/unknown). */
  retryAllowed?: boolean;
  onRetry: () => void;
  onBack: () => void;
  onHome: () => void;
  onOpenSystem?: () => void;
}

function errorOf(tab: BrowserTab): BrowserError {
  if (tab.error) return tab.error;
  return { code: tab.phase === "crashed" ? "ENGINE_CRASHED" : "UNAVAILABLE", retryable: true };
}

/**
 * Trusted error overlay shown in place of the native page view for failed or
 * crashed navigations. TLS failures never offer an "ignore" shortcut; details
 * copied here never include the page URL or native exception text.
 */
export function BrowserErrorView({ tab, retryAllowed = true, onRetry, onBack, onHome, onOpenSystem }: BrowserErrorViewProps) {
  const t = useT();
  const error = errorOf(tab);
  const [copied, setCopied] = useState(false);
  const [copyError, setCopyError] = useState("");
  const methodBlocked = !retryAllowed && tab.retry !== undefined && !tab.retry.replayable;
  const detailText = useMemo(() => {
    const lines = [
      `${t("browser.errorCodeLabel")}: ${error.code}`,
      methodBlocked
        ? `Retry blocked: original request method ${tab.retry?.method ?? "unknown"}`
        : `Retryable: ${error.retryable ? "yes" : "no"}`,
    ];
    if (error.detailId) lines.push(`Reference: ${error.detailId}`);
    return lines.join("\n");
  }, [error.code, error.detailId, error.retryable, methodBlocked, tab.retry?.method, t]);

  const copy = async () => {
    try {
      await writeText(detailText);
      setCopyError("");
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      setCopyError(t("browser.errorCopyFailed"));
    }
  };

  const canRetry = retryAllowed && error.retryable !== false && error.code !== "UNSUPPORTED";
  const isProxy = error.code === "PROXY_FAILED";
  const urlText = tab.committedUrl ?? tab.pendingUrl ?? "";

  return (
    <div className="browser-error" data-testid="browser-error" role="alert" aria-live="assertive">
      <div className="browser-error-inner">
        <AlertTriangle className="browser-error-icon" size={30} aria-hidden="true" />
        <h2 className="browser-error-title">{t("browser.errorTitle")}</h2>
        <div className="browser-error-code">
          <span>{t("browser.errorCodeLabel")}:</span>
          <strong data-testid="browser-error-code">{browserErrorText(error, t)}</strong>
          <code>({error.code})</code>
        </div>
        <p className="browser-error-hint" data-testid="browser-error-hint">{browserErrorHint(error, t)}</p>
        {urlText && <p className="browser-error-detail-url" dir="ltr">{urlText}</p>}
        <div className="browser-error-actions">
          {canRetry && (
            <Button variant="primary" data-testid="browser-retry" onClick={onRetry}>
              <RefreshCw className="mr-1 size-3.5" aria-hidden="true" />
              {t("browser.errorRetry")}
            </Button>
          )}
          {tab.canGoBack && (
            <Button data-testid="browser-error-back" onClick={onBack}>
              <ArrowLeft className="mr-1 size-3.5" aria-hidden="true" />
              {t("browser.errorBack")}
            </Button>
          )}
          <Button data-testid="browser-error-home" onClick={onHome}>
            <Home className="mr-1 size-3.5" aria-hidden="true" />
            {t("browser.errorHome")}
          </Button>
          {isProxy && (
            <Button data-testid="browser-error-proxy-settings" onClick={() => openSettingsSection("browser")}>
              <Settings className="mr-1 size-3.5" aria-hidden="true" />
              {t("browser.errorProxyCheck")}
            </Button>
          )}
          {onOpenSystem && urlText && (
            <Button data-testid="browser-error-open-system" onClick={onOpenSystem}>
              <ExternalLink className="mr-1 size-3.5" aria-hidden="true" />
              {t("browser.errorOpenSystem")}
            </Button>
          )}
        </div>
        {!canRetry && (
          <p className="browser-dialog-note" data-testid="browser-retry-blocked">
            {methodBlocked ? t("browser.errorMethodNotReplayable") : t("browser.errorNotRetryable")}
          </p>
        )}
        <details className="browser-error-details">
          <summary>{t("browser.errorDetailsLabel")}</summary>
          <pre data-testid="browser-error-details">{detailText}</pre>
          <div className="browser-error-copy-row">
            <Button data-testid="browser-error-copy" onClick={() => void copy()}>
              {copied ? <Check className="mr-1 size-3.5" aria-hidden="true" /> : <Copy className="mr-1 size-3.5" aria-hidden="true" />}
              {copied ? t("browser.errorCopied") : t("browser.errorCopy")}
            </Button>
            {copyError && <span role="alert" className="browser-dialog-error">{copyError}</span>}
          </div>
        </details>
      </div>
    </div>
  );
}
