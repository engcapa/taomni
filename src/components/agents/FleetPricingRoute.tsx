import { useEffect, useState } from "react";
import { useT } from "../../lib/i18n";
import { pricingParams, type PricingMode } from "../../lib/orchestration/pricingRoute";
import { dropLegacyPricingDraft, mayRefreshPricing } from "../../stores/usagePricingActions";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { Button } from "../ui/Button";

export function PricingNotice() {
  const t = useT();
  const status = fleet((s) => s.pricingStatus);
  if (status === "pending" || status === "idle") return null;
  const failed = status === "unconfirmed" || status === "superseded";
  const message = status === "superseded" ? "orchestration.usagePricingSuperseded"
    : status === "unconfirmed" ? "orchestration.pricingUnconfirmed"
      : status === "retained" ? "orchestration.pricingRetained" : "orchestration.pricingUpdated";
  return <p role={failed ? "alert" : "status"} className="text-ui-small">{t(message)}</p>;
}

export function FleetPricingRoute() {
  const revision = fleet((s) => s.pricingRevision);
  const allowed = fleet(mayRefreshPricing);
  useEffect(dropLegacyPricingDraft, []);
  return allowed ? <PricingEditor key={revision} revision={revision} /> : null;
}

function PricingEditor({ revision }: { revision: number }) {
  const t = useT();
  const [mode, setMode] = useState<PricingMode | "saved">("saved");
  const [custom, setCustom] = useState("");
  const [endpoint, setEndpoint] = useState("");
  const [submitted, setSubmitted] = useState(false);
  const busy = fleet((s) => s.pricingStatus === "pending");
  const refresh = fleet((s) => s.refreshUsagePricing);
  const route = mode === "saved" ? undefined : {
    proxyMode: mode, proxyUrl: mode === "custom" ? custom : undefined, endpointUrl: endpoint,
  };
  const invalid = !pricingParams(route);
  const showError = invalid && (mode !== "custom" || !!custom.trim());
  const input = "w-full rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2 py-1.5 text-xs text-[var(--taomni-text)]";
  return <section className="border-t border-[var(--taomni-card-border)] pt-3 space-y-2">
    <div className="font-medium text-[var(--taomni-text)]">{t("orchestration.usageProxyMode")}</div>
    <div className="flex flex-wrap items-center gap-2">
      <select aria-label={t("orchestration.usageProxyMode")} data-testid="fleet-settings-pricing-route"
        disabled={busy} value={mode} onChange={(e) => {
          const next = e.target.value as typeof mode;
          setMode(next);
          setCustom("");
          if (next === "saved") setEndpoint("");
          setSubmitted(false);
        }}
        className="rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2 py-1 text-xs text-[var(--taomni-text)]"
      >
        <option value="saved">{t("orchestration.pricingUseSaved")}</option>
        <option value="settings">{t("orchestration.usageProxySettings")}</option>
        <option value="custom">{t("orchestration.usageProxyCustom")}</option>
        <option value="direct">{t("orchestration.usageProxyDirect")}</option>
      </select>
      <Button data-testid="fleet-settings-pricing-refresh" busy={busy} disabled={invalid}
        onClick={() => {
          if (busy || invalid || fleet.getState().pricingRevision !== revision) return;
          setSubmitted(true);
          void refresh(route, revision);
        }}>
        {t("orchestration.usagePricingRefresh")}
      </Button>
    </div>
    <p className="text-ui-small text-[var(--taomni-text-muted)]">{t(mode === "saved"
      ? "orchestration.pricingSavedHelp" : "orchestration.pricingEditHelp")}</p>
    {mode === "custom" && <input data-testid="fleet-settings-pricing-proxy-url" type="text"
      autoComplete="off" spellCheck={false} autoCapitalize="off" disabled={busy} value={custom}
      onChange={(e) => { setCustom(e.target.value); setSubmitted(false); }}
      placeholder={t("orchestration.usageProxyUrlPlaceholder")} aria-label={t("orchestration.usageProxyCustom")} className={input} />}
    {mode !== "saved" && <input data-testid="fleet-settings-pricing-endpoint" type="text"
      autoComplete="off" spellCheck={false} autoCapitalize="off" disabled={busy} value={endpoint}
      onChange={(e) => { setEndpoint(e.target.value); setSubmitted(false); }}
      placeholder={t("orchestration.usageEndpointPlaceholder")} aria-label={t("orchestration.usageEndpointPlaceholder")} className={input} />}
    {showError && <p role="alert" className="text-ui-small">{t("orchestration.pricingInvalid")}</p>}
    {submitted && <PricingNotice />}
  </section>;
}
