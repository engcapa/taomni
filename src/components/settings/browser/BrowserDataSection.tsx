import {BrowserPrivacyClear} from "./BrowserPrivacyClear";
import { useState } from "react";
import { Database, Loader2 } from "lucide-react";
import { Modal } from "../../ui/Modal";
import { useT } from "../../../lib/i18n";
import { confirmAppDialog } from "../../../lib/appDialogs";
import {
  browserDataClear,
  type BrowserDataClearOptions,
  type BrowserDataClearResult,
  type BrowserError,
} from "../../../lib/ipc/browser";
import { BrowserSettingsSection } from "./BrowserSettingsSection";

type ScopeKey = keyof Pick<
  BrowserDataClearOptions,
  "clearHistory" | "clearRestore" | "clearSiteData" | "clearDownloadRecords"
>;

const SCOPE_KEYS: Record<string, ScopeKey> = {
  history: "clearHistory",
  clearhistory: "clearHistory",
  browsinghistory: "clearHistory",
  restore: "clearRestore",
  restorelist: "clearRestore",
  clearrestore: "clearRestore",
  sitedata: "clearSiteData",
  sites: "clearSiteData",
  clearsitedata: "clearSiteData",
  downloads: "clearDownloadRecords",
  downloadrecords: "clearDownloadRecords",
  cleardownloadrecords: "clearDownloadRecords",
};

function retryOptionsFor(
  options: BrowserDataClearOptions,
  failed: { scope: string }[],
): BrowserDataClearOptions {
  const retry: BrowserDataClearOptions = {};
  let matched = false;
  for (const item of failed) {
    const key = SCOPE_KEYS[item.scope.toLowerCase().replace(/[^a-z]/g, "")];
    if (key && options[key]) {
      retry[key] = true;
      matched = true;
    }
  }
  return matched ? retry : options;
}

function errorMessage(error: BrowserError): string {
  return error.message ?? error.detailId ?? error.code;
}

/**
 * Browsing-data management (design §3.4/§8.2). Cleanup uses the narrow
 * `browser_data_clear` command so it also works when the browser is not
 * mounted (Settings lives in the main window without a browser lease).
 */
export function BrowserDataSection() {
  const t = useT();
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<BrowserDataClearResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [lastOptions, setLastOptions] = useState<BrowserDataClearOptions | null>(null);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [clearRestore, setClearRestore] = useState(false);
  const [clearSiteData, setClearSiteData] = useState(false);
  const [clearDownloads, setClearDownloads] = useState(false);

  const scopeLabel = (scope: string): string => {
    const key = SCOPE_KEYS[scope.toLowerCase().replace(/[^a-z]/g, "")];
    switch (key) {
      case "clearRestore": return t("browserSettings.dataClearRestore");
      case "clearSiteData": return t("browserSettings.dataClearSiteData");
      case "clearDownloadRecords": return t("browserSettings.dataClearDownloads");
      case "clearHistory":
      default: return t("browserSettings.dataClearHistory");
    }
  };

  const runClear = async (options: BrowserDataClearOptions) => {
    if (busy) return;
    setBusy(true);
    setError(null);
    setResult(null);
    try {
      const response = await browserDataClear(options);
      setResult(response);
      setLastOptions(response.failed.length > 0 ? retryOptionsFor(options, response.failed) : null);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason ?? ""));
      setLastOptions(options);
    } finally {
      setBusy(false);
    }
  };

  const openHistoryDialog = () => {
    setClearRestore(false);
    setClearSiteData(false);
    setClearDownloads(false);
    setHistoryOpen(true);
  };

  const confirmHistory = () => {
    setHistoryOpen(false);
    void runClear({
      clearHistory: true,
      clearRestore,
      clearSiteData,
      clearDownloadRecords: clearDownloads,
    });
  };

  const clearRestoreList = async () => {
    if (busy) return;
    const ok = await confirmAppDialog({
      title: t("browserSettings.dataClearRestoreConfirmTitle"),
      message: t("browserSettings.dataClearRestoreHint"),
      confirmLabel: t("browserSettings.dataClearConfirm"),
      cancelLabel: t("browserSettings.dataClearCancel"),
      danger: true,
    });
    if (ok) await runClear({ clearRestore: true });
  };

  const clearSiteDataOnly = async () => {
    if (busy) return;
    const ok = await confirmAppDialog({
      title: t("browserSettings.dataClearSiteDataConfirmTitle"),
      message: `${t("browserSettings.dataClearSiteDataHint")}\n\n${t("browserSettings.dataClearSiteDataWarning")}`,
      confirmLabel: t("browserSettings.dataClearConfirm"),
      cancelLabel: t("browserSettings.dataClearCancel"),
      danger: true,
    });
    if (ok) await runClear({ clearSiteData: true });
  };

  const clearDownloadsOnly = async () => {
    if (busy) return;
    const ok = await confirmAppDialog({
      title: t("browserSettings.dataClearDownloadsConfirmTitle"),
      message: t("browserSettings.dataClearDownloadsHint"),
      confirmLabel: t("browserSettings.dataClearConfirm"),
      cancelLabel: t("browserSettings.dataClearCancel"),
      danger: true,
    });
    if (ok) await runClear({ clearDownloadRecords: true });
  };

  const failedScopes = result?.failed ?? [];
  const failedLabels = failedScopes.map((item) => scopeLabel(item.scope)).join(t("browserShellSettings.scopeSeparator"));

  return (
    <BrowserSettingsSection
      id="data"
      title={t("browserSettings.dataTitle")}
      description={t("browserSettings.dataHint")}
      icon={<Database className="h-4 w-4" />}
    >
      <BrowserPrivacyClear/>
      <p data-testid="browser-data-retention" className="mb-3 text-ui-small text-[var(--taomni-text-muted)]">
        {t("browserSettings.dataHistoryNote")}
      </p>
      <div className="flex flex-wrap gap-2">
        <button
          type="button"
          data-testid="browser-data-clear"
          className="taomni-btn h-8 px-3 text-ui-small"
          disabled={busy}
          onClick={openHistoryDialog}
        >
          {busy ? <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" /> : null}
          {t("browserSettings.dataClearHistory")}
        </button>
        <button
          type="button"
          data-testid="browser-restore-list-clear"
          className="taomni-btn h-8 px-3 text-ui-small"
          disabled={busy}
          onClick={() => { void clearRestoreList(); }}
        >
          {t("browserSettings.dataClearRestore")}
        </button>
        <button
          type="button"
          data-testid="browser-site-data-clear"
          className="taomni-btn h-8 px-3 text-ui-small"
          disabled={busy}
          onClick={() => { void clearSiteDataOnly(); }}
        >
          {t("browserSettings.dataClearSiteData")}
        </button>
        <button
          type="button"
          data-testid="browser-downloads-clear"
          className="taomni-btn h-8 px-3 text-ui-small"
          disabled={busy}
          onClick={() => { void clearDownloadsOnly(); }}
        >
          {t("browserSettings.dataClearDownloads")}
        </button>
      </div>
      {busy && (
        <p data-testid="browser-data-working" role="status" className="mt-2 text-ui-small text-[var(--taomni-text-muted)]">
          {t("browserSettings.dataClearWorking")}
        </p>
      )}
      {error && (
        <div role="alert" data-testid="browser-data-error" className="mt-2 flex flex-wrap items-center gap-2 rounded border border-[var(--taomni-danger-border)] p-2 text-ui-small text-ui-danger">
          <span>{t("browserSettings.dataClearFailed")} {error}</span>
          {lastOptions && (
            <button
              type="button"
              data-testid="browser-data-retry"
              className="taomni-btn h-7 px-2 text-ui-small"
              disabled={busy}
              onClick={() => { void runClear(lastOptions); }}
            >
              {t("browserSettings.dataClearRetry")}
            </button>
          )}
        </div>
      )}
      {result && (
        <div
          data-testid="browser-data-result"
          role="status"
          className="mt-2 rounded border border-[var(--taomni-divider)] bg-[var(--taomni-bg)] p-2 text-ui-small"
        >
          {failedScopes.length === 0 ? (
            <p className="text-ui-success">{t("browserSettings.dataClearDone")}</p>
          ) : (
            <>
              <p className="text-ui-danger">
                {t("browserSettings.dataClearPartialFailed", { items: failedLabels })}
              </p>
              <ul className="mt-1 list-disc pl-5 text-[var(--taomni-text-muted)]">
                {failedScopes.map((item) => (
                  <li key={item.scope} data-testid={`browser-data-failed-${item.scope}`}>
                    {scopeLabel(item.scope)}: {errorMessage(item.error)}
                  </li>
                ))}
              </ul>
              {lastOptions && (
                <button
                  type="button"
                  data-testid="browser-data-retry"
                  className="taomni-btn mt-2 h-7 px-2 text-ui-small"
                  disabled={busy}
                  onClick={() => { void runClear(lastOptions); }}
                >
                  {t("browserSettings.dataClearRetry")}
                </button>
              )}
            </>
          )}
        </div>
      )}

      {historyOpen && (
        <Modal
          title={t("browserSettings.dataClearConfirmTitle")}
          testId="browser-data-clear-dialog"
          initialFocus='[data-testid="browser-data-clear-cancel"]'
          onCancel={() => setHistoryOpen(false)}
          footer={(
            <>
              <button
                type="button"
                className="taomni-btn"
                data-testid="browser-data-clear-cancel"
                onClick={() => setHistoryOpen(false)}
              >
                {t("browserSettings.dataClearCancel")}
              </button>
              <button
                type="button"
                className="taomni-btn"
                data-primary="true"
                data-danger="true"
                data-testid="browser-data-clear-confirm"
                onClick={confirmHistory}
              >
                {t("browserSettings.dataClearAction")}
              </button>
            </>
          )}
        >
          <p className="mb-3 text-ui-body">{t("browserSettings.dataClearConfirmBody")}</p>
          <div className="space-y-2">
            <div className="rounded border border-[var(--taomni-divider)] bg-[var(--taomni-bg)] p-2">
              <label className="flex items-start gap-2">
                <input type="checkbox" checked disabled aria-label={t("browserSettings.dataClearHistory")} className="mt-0.5" />
                <span>
                  <span className="block text-ui-body font-medium">{t("browserSettings.dataClearHistory")}</span>
                  <span className="block text-ui-small text-[var(--taomni-text-muted)]">{t("browserSettings.dataClearHistoryHint")}</span>
                </span>
              </label>
            </div>
            <div className="rounded border border-[var(--taomni-divider)] bg-[var(--taomni-bg)] p-2">
              <label className="flex items-start gap-2">
                <input
                  type="checkbox"
                  data-testid="browser-restore-list-clear-option"
                  checked={clearRestore}
                  onChange={(event) => setClearRestore(event.target.checked)}
                  className="mt-0.5"
                />
                <span>
                  <span className="block text-ui-body font-medium">{t("browserSettings.dataClearRestore")}</span>
                  <span className="block text-ui-small text-[var(--taomni-text-muted)]">{t("browserSettings.dataClearRestoreHint")}</span>
                </span>
              </label>
            </div>
            <div className="rounded border border-[var(--taomni-divider)] bg-[var(--taomni-bg)] p-2">
              <label className="flex items-start gap-2">
                <input
                  type="checkbox"
                  data-testid="browser-site-data-clear-option"
                  checked={clearSiteData}
                  onChange={(event) => setClearSiteData(event.target.checked)}
                  className="mt-0.5"
                />
                <span>
                  <span className="block text-ui-body font-medium">{t("browserSettings.dataClearSiteData")}</span>
                  <span className="block text-ui-small text-[var(--taomni-text-muted)]">{t("browserSettings.dataClearSiteDataHint")}</span>
                </span>
              </label>
              {clearSiteData && (
                <p role="alert" data-testid="browser-clear-site-data-warning" className="mt-1 text-ui-small text-ui-danger">
                  {t("browserSettings.dataClearSiteDataWarning")}
                </p>
              )}
            </div>
            <div className="rounded border border-[var(--taomni-divider)] bg-[var(--taomni-bg)] p-2">
              <label className="flex items-start gap-2">
                <input
                  type="checkbox"
                  data-testid="browser-downloads-clear-option"
                  checked={clearDownloads}
                  onChange={(event) => setClearDownloads(event.target.checked)}
                  className="mt-0.5"
                />
                <span>
                  <span className="block text-ui-body font-medium">{t("browserSettings.dataClearDownloads")}</span>
                  <span className="block text-ui-small text-[var(--taomni-text-muted)]">{t("browserSettings.dataClearDownloadsHint")}</span>
                </span>
              </label>
            </div>
          </div>
        </Modal>
      )}
    </BrowserSettingsSection>
  );
}
