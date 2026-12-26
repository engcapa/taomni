import {discardProxyPassword} from "../../../lib/ipc/proxyEditor";
import { useCallback, useEffect, useRef, useState } from "react";
import { Network } from "lucide-react";
import { Modal } from "../../ui/Modal";
import { AppProxyPanel } from "../AppProxyPanel";
import { useT } from "../../../lib/i18n";
import { confirmAppDialog } from "../../../lib/appDialogs";
import { getAppProxyConfig, type AppProxyConfig } from "../../../lib/ipc/proxy";
import type { BrowserNetworkMode, BrowserPreferences } from "../../../lib/ipc/browser";
import type { BrowserPreferencesSaveLabel } from "./browserPreferencesStore";
import { BrowserSettingsSection } from "./BrowserSettingsSection";

export interface BrowserProxySectionProps {
  preferences: BrowserPreferences;
  saving: boolean;
  save: (
    mutate: (preferences: BrowserPreferences) => BrowserPreferences,
    options?: { label?: BrowserPreferencesSaveLabel },
  ) => Promise<boolean>;
  clearError: () => void;
  error: string | null;
}

/** Whether a custom proxy has enough shape to route traffic (host or session). */
export function isProxyConfigured(config: AppProxyConfig): boolean {
  return config.mode === "session" ? Boolean(config.hasSession || config.sessionChange || config.session_id?.trim()) : config.host.trim() !== "";
}

const NETWORK_MODES: { mode: BrowserNetworkMode; labelKey: string }[] = [
  { mode: "none", labelKey: "browserSettings.networkNone" },
  { mode: "app", labelKey: "browserSettings.networkApp" },
  { mode: "custom", labelKey: "browserSettings.networkCustom" },
];

function ApplicationRouteHint() {
  const t = useT();
  const [status, setStatus] = useState("");
  useEffect(() => {
    let current = true;
    let generation = 0;
    const update = async () => {
      const request = ++generation;
      const config = await getAppProxyConfig().catch(() => null);
      if (!current || request !== generation) return;
      setStatus(!config ? "networkAppUnknown" : !config.enabled ? "networkAppDisabled"
        : isProxyConfigured(config) ? "networkAppEnabled" : "networkAppIncomplete");
    };
    void update();
    window.addEventListener("taomni:app-proxy-saved", update);
    return () => {
      current = false;
      window.removeEventListener("taomni:app-proxy-saved", update);
    };
  }, []);
  return (
    <p data-testid="browser-proxy-app-hint" className="text-ui-small text-[var(--taomni-text-muted)]">
      {status && t(`browserSettings.${status}`)} {t("browserSettings.networkAppTestHint")}
    </p>
  );
}

/** Browser-only network route: follow app proxy, custom proxy or direct. */
export function NetworkProxySection({ preferences, saving, save, clearError, error, changed }: BrowserProxySectionProps & { changed: boolean }) {
  const t = useT();
  const [editorOpen, setEditorOpen] = useState(false);
  const mode = preferences.network.mode;
  const custom = preferences.network.custom;

  const chooseMode = (next: BrowserNetworkMode) => {
    if (saving || next === mode) return;
    void save(
      (current) => ({ ...current, network: { ...current.network, mode: next } }),
      { label: "network" },
    );
  };

  const openEditor = () => {
    clearError();
    setEditorOpen(true);
  };

  return (
    <BrowserSettingsSection
      id="network"
      title={t("browserSettings.networkTitle")}
      description={t("browserSettings.networkHint")}
      icon={<Network className="h-4 w-4" />}
      changed={changed}
    >
      <div className="grid grid-cols-[minmax(120px,170px)_minmax(0,1fr)] items-start gap-2">
        <label htmlFor="browser-proxy-mode" className="pt-1.5 text-ui-body">{t("browserSettings.networkModeLabel")}</label>
        <div className="min-w-0 space-y-2">
          <select
            id="browser-proxy-mode"
            data-testid="browser-proxy-mode"
            className="taomni-input h-8 w-full max-w-sm"
            value={mode}
            disabled={saving}
            onChange={(event) => chooseMode(event.target.value as BrowserNetworkMode)}
          >
            {NETWORK_MODES.map((option) => (
              <option key={option.mode} value={option.mode}>{t(option.labelKey)}</option>
            ))}
          </select>
          {mode === "custom" && (
            <div
              data-testid="browser-proxy-custom-summary"
              className="flex flex-wrap items-center gap-2 rounded border border-[var(--taomni-divider)] bg-[var(--taomni-bg)] p-2 text-ui-small"
            >
              <span className={isProxyConfigured(custom) ? "text-[var(--taomni-text)]" : "text-[var(--taomni-text-muted)]"}>
                {isProxyConfigured(custom)
                  ? t("browserSettings.networkCustomConfigured")
                  : t("browserSettings.networkCustomUnset")}
              </span>
              <button
                type="button"
                data-testid="browser-proxy-custom"
                className="taomni-btn h-7 px-2.5 text-ui-small"
                disabled={saving}
                onClick={openEditor}
              >
                {t("browserSettings.networkCustomEdit")}
              </button>
            </div>
          )}
          {mode === "app" && <ApplicationRouteHint />}
        </div>
      </div>
      {editorOpen && (
        <ProxyEditorModal
          title={t("browserSettings.networkCustomTitle")}
          description={t("browserSettings.networkHint")}
          initial={custom}
          passwordLabel={t("browserSettings.networkCustomTitle")}
          testIdPrefix="browser-proxy"
          saving={saving}
          error={error}
          onCancel={() => setEditorOpen(false)}
          onSave={async (config) => {
            const ok = await save(
              (current) => ({
                ...current,
                network: { ...current.network, mode: "custom", custom: config },
              }),
              { label: "network" },
            );
            if (ok) setEditorOpen(false);
            return ok;
          }}
        />
      )}
    </BrowserSettingsSection>
  );
}

export interface ProxyEditorModalProps {
  title: string;
  description: string;
  initial: AppProxyConfig;
  passwordLabel: string;
  /** Prefix for modal/test ids, e.g. `browser-proxy` or `browser-local-proxy`. */
  testIdPrefix: string;
  saving: boolean;
  error: string | null;
  onSave: (config: AppProxyConfig) => Promise<boolean>;
  onCancel: () => void;
}

/**
 * Separate edit layer for a custom browser proxy (design §3.4: forms that
 * need committing live in their own layer and protect unsaved edits).
 */
export function ProxyEditorModal({
  title,
  description,
  initial,
  passwordLabel,
  testIdPrefix,
  saving,
  error,
  onSave,
  onCancel,
}: ProxyEditorModalProps) {
  const t = useT();
  const [draft, setDraft] = useState<AppProxyConfig>(initial);
  const [status, setStatus] = useState<{ ok: boolean; text: string } | null>(null);
  const staged=useRef<AppProxyConfig|null>(null);
  const release=(c:AppProxyConfig|null)=>{if(c?.projectionVersion===1 && c.passwordChange)void discardProxyPassword(c,c.passwordChange).catch(()=>undefined)};
  useEffect(()=>()=>{release(staged.current);staged.current=null},[]);
  const [pendingPassword, setPendingPassword] = useState(false);
  const pendingPasswordRef = useRef(false);
  const markPendingPassword = useCallback((pending: boolean) => {
    pendingPasswordRef.current = pending;
    setPendingPassword(pending);
  }, []);
  const dirty = pendingPassword || JSON.stringify(draft) !== JSON.stringify(initial);

  const handlePanelSave = useCallback((config: AppProxyConfig) => {
    if(staged.current?.passwordChange!==config.passwordChange)release(staged.current);
    staged.current=config;setDraft(config);
  }, []);
  const handlePanelMessage = useCallback((message: { ok: boolean; text: string } | null) => {
    setStatus(message);
  }, []);

  const requestClose = async () => {
    if (saving) return;
    if (!dirty) {
      onCancel();
      return;
    }
    const discard = await confirmAppDialog({
      title: t("browserSettings.proxyDirtyDiscardTitle"),
      message: t("browserSettings.proxyDirtyDiscardBody"),
      confirmLabel: t("browserSettings.proxyDirtyDiscard"),
      cancelLabel: t("browserSettings.proxyDirtyKeepEditing"),
      danger: true,
    });
    if (discard) onCancel();
  };

  const submit = async () => {
    if (saving || pendingPasswordRef.current) return;
    await onSave(draft);
  };

  return (
    <Modal
      title={title}
      testId={`${testIdPrefix}-modal`}
      initialFocus={`[data-testid="${testIdPrefix}-mode-session"]`}
      onCancel={() => { void requestClose(); }}
      footer={(
        <>
          <button
            type="button"
            className="taomni-btn"
            data-testid={`${testIdPrefix}-cancel`}
            disabled={saving}
            onClick={() => { void requestClose(); }}
          >
            {t("browserSettings.cancel")}
          </button>
          <button
            type="button"
            className="taomni-btn"
            data-primary="true"
            data-testid={`${testIdPrefix}-save`}
            aria-describedby={pendingPassword ? `${testIdPrefix}-password-pending` : undefined}
            disabled={saving || pendingPassword}
            onClick={() => { void submit(); }}
          >
            {saving ? t("browserSettings.saving") : t("browserSettings.save")}
          </button>
        </>
      )}
    >
      <p className="mb-3 text-ui-small text-[var(--taomni-text-muted)]">{description}</p>
      <AppProxyPanel
        value={draft}
        onDraft={handlePanelSave}
        testHost="www.bing.com"
        passwordKind="browser_proxy_password"
        passwordLabel={passwordLabel}
        testIdPrefix={testIdPrefix}
        testButtonTestId={`${testIdPrefix}-test`}
        testLabel={t("browserShellSettings.proxyTest")}
        onMessage={handlePanelMessage}
        onPendingPassword={markPendingPassword}
      />
      {pendingPassword && (
        <p id={`${testIdPrefix}-password-pending`} data-testid={`${testIdPrefix}-password-pending`} role="status" className="text-ui-small text-[var(--taomni-text-muted)]">
          {t("browserSettings.proxyPasswordPending")}
        </p>
      )}
      <div className="mt-3 flex flex-wrap items-center gap-2 text-ui-small">
        <span className="text-[var(--taomni-text-muted)]">{t("browserShellSettings.proxyStatusLabel")}</span>
        <span
          data-testid={`${testIdPrefix}-status`}
          role="status"
          className={status ? (status.ok ? "text-ui-success" : "text-ui-danger") : "text-[var(--taomni-text-muted)]"}
        >
          {status?.text ?? t("browserSettings.proxyStatusIdle")}
        </span>
      </div>
      {error && (
        <div className="mt-2 flex flex-wrap items-center gap-2">
          <p role="alert" data-testid={`${testIdPrefix}-save-error`} className="text-ui-small text-ui-danger">{error}</p>
          <button
            type="button"
            data-testid={`${testIdPrefix}-retry`}
            className="taomni-btn h-7 px-2 text-ui-small"
            disabled={saving || pendingPassword}
            onClick={() => { void submit(); }}
          >
            {t("browserSettings.dataClearRetry")}
          </button>
        </div>
      )}
    </Modal>
  );
}
