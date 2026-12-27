import {SecurityGroup,BrowserIdentitySettings,DownloadsSettings,BrowserSecurityFacts,useSecurityScope} from "./browser/SecuritySections";
import { useCallback, useEffect } from "react";
import { AppWindow, RotateCcw } from "lucide-react";
import { useT } from "../../lib/i18n";
import { confirmAppDialog } from "../../lib/appDialogs";
import { BROWSER_PREFERENCES_CHANGED_EVENT } from "../../lib/settingsNavigation";
import { SettingsAnchor } from "./panel/search";
import { PopupPermissions } from "./browser/PopupPermissions";
import { BrowserDataSection } from "./browser/BrowserDataSection";
import { LinkTargetSection, SearchEngineSection } from "./browser/LinkSearchSections";
import { LocalHtmlSection } from "./browser/LocalHtmlSection";
import { NetworkProxySection } from "./browser/ProxySections";
import { changedSections } from "./browser/defaults";
import {
  useBrowserPreferencesStore,
  type BrowserPreferencesSaveLabel,
} from "./browser/browserPreferencesStore";

/**
 * Settings → Browser (design §3.4). One self-managed panel owns the browser
 * preference service so the surrounding Settings view never grows browser
 * state: link opening, search engine, network proxy, browsing data and local
 * HTML policy, each anchored for search/deep links.
 */
export function BrowserSettingsPanel() {
  const t = useT();
  const security=useSecurityScope();
  const confirmed = useBrowserPreferencesStore((s) => s.confirmed);
  const loading = useBrowserPreferencesStore((s) => s.loading);
  const saving = useBrowserPreferencesStore((s) => s.saving);
  const error = useBrowserPreferencesStore((s) => s.error);
  const errorKind = useBrowserPreferencesStore((s) => s.errorKind);
  const justSaved = useBrowserPreferencesStore((s) => s.justSaved);
  const lastFailed = useBrowserPreferencesStore((s) => s.lastFailed);
  const load = useBrowserPreferencesStore((s) => s.load);
  const ownerVersion = useBrowserPreferencesStore((s) => s.ownerVersion);
  const refresh = useBrowserPreferencesStore((s) => s.refresh);
  const save = useBrowserPreferencesStore((s) => s.save);
  const retry = useBrowserPreferencesStore((s) => s.retry);
  const resetDefaults = useBrowserPreferencesStore((s) => s.resetDefaults);
  const clearError = useBrowserPreferencesStore((s) => s.clearError);

  useEffect(() => {
    // Re-entering Settings must read the active identity, not reuse a last-visit cache.
    void load(true);
  }, [load, ownerVersion]);

  // Another window (or the migration helper) changed browser preferences.
  useEffect(() => {
    const onChanged = () => { void refresh(); };
    window.addEventListener(BROWSER_PREFERENCES_CHANGED_EVENT, onChanged);
    return () => window.removeEventListener(BROWSER_PREFERENCES_CHANGED_EVENT, onChanged);
  }, [refresh]);

  const reset = useCallback(async () => {
    const ok = await confirmAppDialog({
      title: t("browserSettings.resetConfirmTitle"),
      message: t("browserSettings.resetConfirmBody"),
      confirmLabel: t("browserSettings.resetConfirm"),
      cancelLabel: t("browserSettings.cancel"),
    });
    if (ok) await resetDefaults();
  }, [resetDefaults, t]);

  const errorHeading = (() => {
    if (errorKind === "load") return t("browserSettings.loadFailed");
    switch (lastFailed?.label as BrowserPreferencesSaveLabel | undefined) {
      case "linkTarget": return t("browserSettings.linkTargetSaveFailed");
      case "search":
      case "searchTemplate": return t("browserSettings.searchEngineSaveFailed");
      case "network": return t("browserSettings.networkSaveFailed");
      case "localProxy": return t("browserSettings.networkSaveFailed");
      case "reset": return t("browserSettings.resetFailed");
      default: return t("browserShellSettings.saveFailed");
    }
  })();

  const changed = confirmed ? changedSections(confirmed) : null;

  return (
    <section
      data-testid="browser-settings-panel"
      className="mb-5 rounded-lg border border-[var(--taomni-divider)] bg-[var(--taomni-panel-bg)] p-4 text-ui-body"
    >
      <div className="mb-3 flex flex-wrap items-start gap-2">
        <span className="mt-0.5 shrink-0 text-[var(--taomni-accent)]" aria-hidden="true">
          <AppWindow className="h-4 w-4" />
        </span>
        <div className="min-w-0 flex-1">
          <h2 className="text-ui-title font-semibold">{t("settings.browserTitle")}</h2>
          <p className="mt-1 text-ui-small text-[var(--taomni-text-muted)]">{t("browserSettings.intro")}</p>
        </div>
        <div className="flex shrink-0 flex-wrap items-center gap-2">
          {changed && changed.sections > 0 && (
            <span
              data-testid="browser-settings-changed"
              className="rounded border border-[var(--taomni-accent)] px-1.5 py-px text-ui-caption text-[var(--taomni-accent)]"
            >
              {t("browserSettings.modifiedCount", { count: changed.sections })}
            </span>
          )}
          <span
            data-testid="browser-settings-status"
            role="status"
            aria-live="polite"
            className="text-ui-small text-[var(--taomni-text-muted)]"
          >
            {saving ? t("browserSettings.saving") : justSaved && !error ? t("browserSettings.saved") : ""}
          </span>
          <button
            type="button"
            data-testid="browser-settings-reset"
            className="taomni-btn inline-flex h-7 shrink-0 items-center gap-1 px-2.5 text-ui-small"
            disabled={saving || !changed || changed.sections === 0}
            onClick={() => { void reset(); }}
          >
            <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
            {t("browserSettings.resetDefaults")}
          </button>
        </div>
      </div>

      {error && (
        <div
          role="alert"
          data-testid="browser-settings-error"
          className="mb-3 flex flex-wrap items-center gap-2 rounded border border-[var(--taomni-danger-border)] bg-[var(--taomni-danger-bg)] p-2 text-ui-small text-[var(--taomni-danger-text)]"
        >
          <span className="min-w-0 flex-1">
            <span className="block font-medium">{errorHeading}</span>
            {error && <span className="block select-text break-all opacity-80">{error}</span>}
          </span>
          <button
            type="button"
            data-testid="browser-settings-retry"
            className="taomni-btn h-7 shrink-0 px-2.5 text-ui-small"
            disabled={saving || loading}
            onClick={() => { void retry(); }}
          >
            {t("browserSettings.retry")}
          </button>
        </div>
      )}

      {!confirmed && loading && (
        <div
          data-testid="browser-settings-loading"
          role="status"
          className="flex items-center gap-2 p-2 text-ui-body text-[var(--taomni-text-muted)]"
        >
          {t("browserSettings.loading")}
        </div>
      )}

      {confirmed && (
        <>
          <SecurityGroup id="general">
          <SettingsAnchor id="browser-links">
            <LinkTargetSection
              preferences={confirmed}
              saving={saving}
              save={save}
              clearError={clearError}
              error={error}
              changed={changed?.links ?? false}
            />
          </SettingsAnchor>
          <SettingsAnchor id="browser-search">
            <SearchEngineSection
              preferences={confirmed}
              saving={saving}
              save={save}
              clearError={clearError}
              error={errorKind === "save" ? error : null}
              changed={changed?.search ?? false}
            />
          </SettingsAnchor>
          </SecurityGroup>
          <SettingsAnchor id="browser-identities"><SecurityGroup id="identities"><BrowserIdentitySettings/></SecurityGroup></SettingsAnchor>
          <SecurityGroup id="network"><SettingsAnchor id="browser-network">
            <NetworkProxySection
              preferences={confirmed}
              saving={saving}
              save={save}
              clearError={clearError}
              error={errorKind === "save" ? error : null}
              changed={changed?.network ?? false}
            />
          </SettingsAnchor>
          </SecurityGroup>
          <SecurityGroup id="privacy"><SettingsAnchor id="browser-data">
            <BrowserDataSection />
            <PopupPermissions />
          </SettingsAnchor>
          </SecurityGroup>
          <SettingsAnchor id="browser-downloads"><SecurityGroup id="downloads"><DownloadsSettings data={security}/></SecurityGroup></SettingsAnchor>
          <SecurityGroup id="local"><SettingsAnchor id="browser-local-html">
            <LocalHtmlSection
              key={ownerVersion}
              preferences={confirmed}
              saving={saving}
              save={save}
              clearError={clearError}
              error={errorKind === "save" ? error : null}
              changed={changed?.localHtml ?? false}
              onPreferencesChanged={refresh}
            />
          </SettingsAnchor>
          </SecurityGroup>
          <SettingsAnchor id="browser-about"><SecurityGroup id="about"><BrowserSecurityFacts data={security}/></SecurityGroup></SettingsAnchor>
          <p className="mt-1 text-ui-caption text-[var(--taomni-text-muted)]">{t("browserSettings.migrationNote")}</p>
        </>
      )}
    </section>
  );
}
