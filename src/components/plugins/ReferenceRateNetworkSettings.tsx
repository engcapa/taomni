import { useEffect, useMemo } from "react";
import { useT } from "../../lib/i18n";
import type { PluginFrontendApi } from "../../lib/pluginFrontendHost";
import type { ModuleNetworkConfig } from "../../lib/ipc/plugin";
import { createModuleNetworkStore } from "../../stores/moduleNetworkStore";
import { AppProxyPanel } from "../settings/AppProxyPanel";
import { Button } from "../ui/Button";

interface Props {
  invoke: PluginFrontendApi["invoke"];
  busy: boolean;
  onReady: (ready: boolean) => void;
}

export function ReferenceRateNetworkSettings({ invoke, busy, onReady }: Props) {
  const t = useT();
  const useStore = useMemo(() => createModuleNetworkStore({
    load: () => invoke("calculator/rates/network/read"),
    save: (config) => invoke("calculator/rates/network/write", config),
  }), [invoke]);
  const { config, load, save, retry, saving, loading, error } = useStore();
  useEffect(() => { void load(); }, [load]);
  useEffect(() => { onReady(Boolean(config && !saving && !error)); }, [config, saving, error, onReady]);

  return <fieldset data-testid="calculator-rate-network" disabled={busy} className="min-w-0 space-y-2">
    {config ? <>
      <label className="flex flex-wrap items-center gap-2">
        {t("plugins.networkRoute")}
        <select className="taomni-input" data-testid="calculator-rate-proxy-mode" value={config.mode}
          onChange={(event) => {
            const mode = event.currentTarget.value as ModuleNetworkConfig["mode"];
            void save({ ...config, mode }).catch(() => {});
          }}>
          <option value="app">{t("plugins.networkApplication")}</option>
          <option value="custom">{t("plugins.networkCustom")}</option>
          <option value="none">{t("plugins.networkNone")}</option>
        </select>
      </label>
      {config.mode === "custom" && <AppProxyPanel value={config.custom} testHost="www.ecb.europa.eu"
        passwordKind="calculator_proxy_password" passwordLabel="Calculator Exchange Rates Proxy Password"
        onSave={(custom) => save({ ...useStore.getState().config!, custom })} />}
    </> : loading ? <p role="status">{t("plugins.networkLoading")}</p> : null}
    <div role={error ? undefined : "status"} className="text-ui-small text-[var(--taomni-text-muted)]"
      data-testid="calculator-rate-proxy-status" data-state={error ? "failed" : saving || loading ? "saving" : config ? "saved" : "loading"}>
      {error ? <><span role="alert">{error}</span> <Button variant="ghost"
        onClick={() => { void retry().catch(() => {}); }}>{t("plugins.networkRetry")}</Button></>
        : saving ? t("plugins.networkSaving") : config ? t("plugins.networkSaved") : null}
    </div>
  </fieldset>;
}
