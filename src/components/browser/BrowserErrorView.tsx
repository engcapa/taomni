import {externalRecovery,failedOrigin} from "./errorRecovery";
import { useMemo, useRef, useState } from "react";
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
  onSandbox?:()=>Promise<boolean>;
  onOpenSystem?: () => void | Promise<void>;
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
export function BrowserErrorView({ tab, retryAllowed = true, onRetry, onBack, onHome, onOpenSystem, onSandbox }: BrowserErrorViewProps) {
  const t = useT();
  const error = errorOf(tab);
  const busyRef=useRef(false);
  const [busy,setBusy]=useState(false), [openFailed,setOpenFailed]=useState(false);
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

  const sandboxNeeded=error.detailId==="sandbox-consent-required";
  const launchCause = error.detailId === "sandbox-launch-host-denied" ? "host-denied"
    : error.detailId === "sandbox-launch-display-unavailable" ? "display-unavailable" : undefined;
  const launchUnverified = error.detailId === "sandbox-launch-unverified" || launchCause !== undefined;
  const launchMessage = launchCause === "host-denied" ? "sandboxLaunchHostDenied"
    : launchCause === "display-unavailable" ? "sandboxLaunchDisplayUnavailable" : "sandboxLaunchUnverified";
  const sandboxHint=sandboxNeeded?"sandboxLimited":launchUnverified?"sandboxLaunchUnverified":
    error.detailId==="sandbox-required"?"sandboxRequired":null;
  const [sandboxResult,setSandboxResult]=useState<"approved"|"declined"|"failed"|null>(null);
  const review=async()=>{if(!onSandbox||busyRef.current)return;busyRef.current=true;setBusy(true);try{setSandboxResult(await onSandbox()?"approved":"declined")}catch{setSandboxResult("failed")}finally{busyRef.current=false;setBusy(false)}};
  const tls=error.code==="TLS_FAILED";
  const canRetry = !launchUnverified && (!sandboxNeeded||sandboxResult==="approved") && retryAllowed && (error.retryable !== false || (tls&&externalRecovery(tab))) && error.code !== "UNSUPPORTED";
  const isProxy = error.code === "PROXY_FAILED";
  const urlText=failedOrigin(tab);
  const open=async()=>{if(!onOpenSystem||busyRef.current)return;busyRef.current=true;setBusy(true);setOpenFailed(false);try{await onOpenSystem()}catch{setOpenFailed(true)}finally{busyRef.current=false;setBusy(false)}};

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
        <p className="browser-error-hint" data-testid="browser-error-hint" data-sandbox-state={sandboxHint ?? undefined} data-sandbox-cause={launchCause}>{sandboxHint?t(`browserSettings.security.${launchUnverified ? launchMessage : sandboxHint}`):browserErrorHint(error, t)}</p>
        {sandboxNeeded&&<div data-testid="browser-sandbox-review">
          {onSandbox&&sandboxResult!=="approved"&&tab.retry?.replayable&&<Button disabled={busy} data-testid="browser-sandbox-review-open" onClick={()=>void review()}>{t("browserSettings.security.sandboxReview")}</Button>}
          {sandboxResult&&<p role="status" data-testid="browser-sandbox-result">{t(`browserSettings.security.sandbox-${sandboxResult}`)}</p>}
        </div>}
        {urlText && <p data-testid="browser-failed-origin" data-origin={urlText} className="browser-error-detail-url" dir="ltr">{urlText}</p>}
        {tls&&<details data-testid="browser-tls-guidance"><summary>{t("browserSettings.security.tlsDetails")}</summary>
          <p data-testid="browser-tls-next">{t("browserSettings.security.tlsGuidance")}</p>
          <p>{t(`browserSettings.security.${error.detailId?.startsWith("cert-")?error.detailId:"certificate"}`)}</p>
          {error.certificate?.subject&&<p>{t("browser.site.subject")}: <bdi>{error.certificate.subject}</bdi></p>}
          {error.certificate?.issuer&&<p>{t("browser.site.issuer")}: <bdi>{error.certificate.issuer}</bdi></p>}
          {!error.certificate?.subject&&!error.certificate?.issuer&&<p>{t("browser.site.notExposed")}</p>}
        </details>}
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
          {onOpenSystem && !launchUnverified && externalRecovery(tab) && (
            <Button data-testid="browser-error-open-system" disabled={busy} onClick={()=>void open()}>
              <ExternalLink className="mr-1 size-3.5" aria-hidden="true" />
              {t("browser.errorOpenSystem")}
            </Button>
          )}
        </div>
        {openFailed&&<p role="status">{t("browserSettings.security.externalFailed")}</p>}
        {!canRetry && !sandboxNeeded && (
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
