import { useState } from "react";
import { Code2, Loader2, ShieldAlert } from "lucide-react";
import {LocalProjectSettings} from "./LocalProjectSettings";
import { SettingsSwitch } from "../../ui/SettingsSwitch";
import { useT } from "../../../lib/i18n";
import type { BrowserNetworkMode, BrowserPreferences } from "../../../lib/ipc/browser";
import type { BrowserPreferencesSaveLabel } from "./browserPreferencesStore";
import { BrowserSettingsSection } from "./BrowserSettingsSection";
import { isProxyConfigured, ProxyEditorModal } from "./ProxySections";
import { useBrowserMigrationNotice } from "./useBrowserMigrationNotice";

export interface LocalHtmlSectionProps {
  preferences: BrowserPreferences;
  saving: boolean;
  save: (
    mutate: (preferences: BrowserPreferences) => BrowserPreferences,
    options?: { label?: BrowserPreferencesSaveLabel },
  ) => Promise<boolean>;
  clearError: () => void;
  error: string | null;
  changed: boolean;
  onPreferencesChanged: () => void;
}

const LOCAL_PROXY_MODES: { mode: BrowserNetworkMode; labelKey: string }[] = [
  { mode: "app", labelKey: "html.networkProxyApp" },
  { mode: "custom", labelKey: "html.networkProxyCustom" },
  { mode: "none", labelKey: "html.networkProxyNone" },
];

/** Local HTML script/network/proxy policy and legacy migration status. */
export function LocalHtmlSection({
  preferences,
  saving,
  save,
  clearError,
  error,
  changed,
  onPreferencesChanged,
}: LocalHtmlSectionProps) {
  const t = useT();
  const [editorOpen, setEditorOpen] = useState(false);
  const local = preferences.localHtml;
  const { notice, retrying, retry, readback } = useBrowserMigrationNotice(preferences, onPreferencesChanged);
  const foreign = notice.owner !== undefined && notice.owner !== preferences.regularOwner;

  const toggleScripts = async () => {
    const ok = await save(
      (current) => ({
        ...current,
        localHtml: { ...current.localHtml, scripts: !current.localHtml.scripts },
      }),
      { label: "localHtml" },
    );
    if (!ok) throw new Error(t("browserShellSettings.saveFailed"));
  };

  const chooseNetwork = (value: "block" | "ask") => {
    if (saving || value === local.networkPolicy) return;
    void save(
      (current) => ({ ...current, localHtml: { ...current.localHtml, networkPolicy: value } }),
      { label: "localHtml" },
    );
  };

  const chooseProxyMode = (mode: BrowserNetworkMode) => {
    if (saving || mode === local.network.mode) return;
    void save(
      (current) => ({
        ...current,
        localHtml: {
          ...current.localHtml,
          network: { ...current.localHtml.network, mode },
        },
      }),
      { label: "localProxy" },
    );
  };

  const openEditor = () => {
    clearError();
    setEditorOpen(true);
  };

  const showMigration = notice.status !== "none" || notice.reasons.length > 0 || notice.networkBlocked === true;
  const failedMigration = notice.status === "failed";
  const corruptMigration = notice.reasons.some((reason) => [
    "legacy-corrupt", "scripts-invalid", "network-invalid", "proxy-mode-invalid", "proxy-invalid",
  ].includes(reason));
  const proxyMissing = notice.networkBlocked === true
    || notice.reasons.some((reason) => reason.startsWith("proxy-"));

  return (
    <BrowserSettingsSection
      id="local-html"
      title={t("browserSettings.localHtmlTitle")}
      description={t("browserSettings.localHtmlHint")}
      icon={<Code2 className="h-4 w-4" />}
      changed={changed}
    >
      {showMigration && (
        <div
          data-testid="browser-local-html-migration"
          data-status={notice.status}
          data-readback={readback}
          data-settings-revision={preferences.revision}
          className="mb-3 rounded border border-[var(--taomni-divider)] bg-[var(--taomni-bg)] p-2 text-ui-small"
        >
          <div className="flex items-start gap-2">
            <ShieldAlert className="mt-0.5 h-4 w-4 shrink-0 text-[var(--taomni-accent)]" aria-hidden="true" />
            <div className="min-w-0 flex-1 space-y-1">
              {foreign || readback === "historical" ? (
                <p data-testid="browser-local-html-migration-history">{t("browserSettings.localHtmlMigrationHistorical")}</p>
              ) : readback === "pending" ? (
                <div role="status" data-testid="browser-local-html-migration-pending">
                  <p>{t("browserSettings.localHtmlMigrationReadbackPending")}</p>
                  <button type="button" className="taomni-btn mt-1 h-7 px-2 text-ui-small" onClick={onPreferencesChanged}>
                    {t("browserSettings.localHtmlMigrationReadAgain")}
                  </button>
                </div>
              ) : failedMigration ? (
                <p className="text-ui-danger" data-testid="browser-local-html-migration-failed">
                  {t("browserSettings.localHtmlMigrationFailed")}
                </p>
              ) : notice.status === "migrated" && !corruptMigration ? (
                <p data-testid="browser-local-html-migration-done">{t("browserSettings.localHtmlMigrationDone")}</p>
              ) : null}
              {!foreign && !failedMigration && (corruptMigration || notice.status === "partial") && (
                <p className="text-ui-danger" data-testid="browser-local-html-migration-corrupt">
                  {t("browserSettings.localHtmlMigrationCorrupt")}
                </p>
              )}
              {!foreign && !failedMigration && proxyMissing && (
                <p data-testid="browser-local-html-migration-proxy-missing">
                  {t("browserSettings.localHtmlMigrationProxyMissing")}
                </p>
              )}
              {!foreign && notice.reasons.length > 0 && (
                <ul className="list-disc pl-5 text-[var(--taomni-text-muted)]">
                  {notice.reasons.map((reason) => (
                    <li key={reason} data-testid="browser-local-html-migration-reason">
                      {t("browserSettings.localHtmlMigrationReason", { reason })}
                    </li>
                  ))}
                </ul>
              )}
              {!foreign && notice.status === "failed" && notice.detail && (
                <p className="text-[var(--taomni-text-muted)]" data-testid="browser-local-html-migration-detail">{notice.detail}</p>
              )}
              {!foreign && failedMigration && (
                <button
                  type="button"
                  data-testid="browser-local-html-migration-retry"
                  className="taomni-btn h-7 px-2 text-ui-small"
                  disabled={retrying}
                  onClick={() => { void retry(); }}
                >
                  {retrying ? <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" /> : null}
                  {t("browserSettings.localHtmlMigrationRetry")}
                </button>
              )}
            </div>
          </div>
        </div>
      )}

      <div className="mb-3">
        <SettingsSwitch
          data-testid="browser-local-html-scripts"
          label={t("browserSettings.localHtmlScripts")}
          description={t("browserSettings.localHtmlScriptsHint")}
          icon={<Code2 className="h-4 w-4" />}
          checked={local.scripts}
          saving={saving}
          onToggle={toggleScripts}
        />
      </div>

      <div className="grid grid-cols-[minmax(120px,190px)_minmax(0,1fr)] items-start gap-2">
        <label htmlFor="browser-local-html-network" className="pt-1.5 text-ui-body">{t("browserSettings.localHtmlNetwork")}</label>
        <div className="min-w-0 space-y-1">
          <select
            id="browser-local-html-network"
            data-testid="browser-local-html-network"
            className="taomni-input h-8 w-full max-w-sm"
            value={local.networkPolicy}
            disabled={saving}
            onChange={(event) => chooseNetwork(event.target.value as "block" | "ask")}
          >
            <option value="block">{t("browserSettings.localHtmlNetworkBlock")}</option>
            <option value="ask">{t("browserSettings.localHtmlNetworkAsk")}</option>
          </select>
          <p className="text-ui-small text-[var(--taomni-text-muted)]">{t("browserSettings.localHtmlNetworkHint")}</p>
        </div>

        <label htmlFor="browser-local-html-proxy-mode" className="pt-1.5 text-ui-body">{t("browserSettings.localHtmlProxyTitle")}</label>
        <div className="min-w-0 space-y-2">
          <select
            id="browser-local-html-proxy-mode"
            data-testid="browser-local-html-proxy-mode"
            className="taomni-input h-8 w-full max-w-sm"
            value={local.network.mode}
            disabled={saving}
            onChange={(event) => chooseProxyMode(event.target.value as BrowserNetworkMode)}
          >
            {LOCAL_PROXY_MODES.map((option) => (
              <option key={option.mode} value={option.mode}>{t(option.labelKey)}</option>
            ))}
          </select>
          {local.network.mode === "custom" && (
            <div
              data-testid="browser-local-html-proxy-summary"
              className="flex flex-wrap items-center gap-2 rounded border border-[var(--taomni-divider)] bg-[var(--taomni-bg)] p-2 text-ui-small"
            >
              <span className={isProxyConfigured(local.network.custom) ? "text-[var(--taomni-text)]" : "text-[var(--taomni-text-muted)]"}>
                {isProxyConfigured(local.network.custom)
                  ? t("browserSettings.networkCustomConfigured")
                  : t("browserSettings.networkCustomUnset")}
              </span>
              <button
                type="button"
                data-testid="browser-local-html-custom"
                className="taomni-btn h-7 px-2.5 text-ui-small"
                disabled={saving}
                onClick={openEditor}
              >
                {t("browserSettings.networkCustomEdit")}
              </button>
            </div>
          )}
          <p className="text-ui-small text-[var(--taomni-text-muted)]">{t("browserSettings.localHtmlProxyHint")}</p>
        </div>
      </div>

      <LocalProjectSettings/>
      {editorOpen && (
        <ProxyEditorModal
          title={t("browserSettings.localHtmlProxyTitle")}
          description={t("browserSettings.localHtmlProxyHint")}
          initial={local.network.custom}
          passwordLabel={t("browserSettings.localHtmlProxyTitle")}
          testIdPrefix="browser-local-proxy"
          saving={saving}
          error={error}
          onCancel={() => setEditorOpen(false)}
          onSave={async (config) => {
            const ok = await save(
              (current) => ({
                ...current,
                localHtml: {
                  ...current.localHtml,
                  network: { ...current.localHtml.network, mode: "custom", custom: config },
                },
              }),
              { label: "localProxy" },
            );
            if (ok) setEditorOpen(false);
            return ok;
          }}
        />
      )}
    </BrowserSettingsSection>
  );
}
