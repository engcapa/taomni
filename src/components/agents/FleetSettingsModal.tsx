import { useState } from "react";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useT } from "../../lib/i18n";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";
import { FleetProviderAccounts } from "./FleetProviderAccounts";
import { FleetCliSection } from "./FleetCliSection";
import { FleetMobileDevicesSection } from "./FleetMobileDevicesSection";
import { FleetP3ControlsSection } from "./FleetP3ControlsSection";

const PRICING_ROUTE_STORAGE_KEY = "taomni.fleet.pricingRoute";
type PricingProxyMode = "settings" | "custom" | "direct";

interface SavedPricingRoute {
  proxyMode: PricingProxyMode;
  proxyUrl: string;
  endpointUrl: string;
}

function loadSavedPricingRoute(): SavedPricingRoute {
  try {
    const raw = window.localStorage.getItem(PRICING_ROUTE_STORAGE_KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as Partial<SavedPricingRoute>;
      const mode: PricingProxyMode =
        parsed.proxyMode === "custom" || parsed.proxyMode === "direct" ? parsed.proxyMode : "settings";
      return {
        proxyMode: mode,
        proxyUrl: typeof parsed.proxyUrl === "string" ? parsed.proxyUrl : "",
        endpointUrl: typeof parsed.endpointUrl === "string" ? parsed.endpointUrl : "",
      };
    }
  } catch {
    // Ignore storage read errors in restricted environments.
  }
  return { proxyMode: "settings", proxyUrl: "", endpointUrl: "" };
}

function savePricingRoute(route: SavedPricingRoute): void {
  try {
    window.localStorage.setItem(PRICING_ROUTE_STORAGE_KEY, JSON.stringify(route));
  } catch {
    // Ignore storage write errors in restricted environments.
  }
}

interface FleetSettingsModalProps {
  maxConcurrentSlots: number;
  onClose: () => void;
  onSave: (slots: number) => Promise<boolean>;
}

export function FleetSettingsModal({ maxConcurrentSlots, onClose, onSave }: FleetSettingsModalProps) {
  const t = useT();
  const initialRoute = loadSavedPricingRoute();
  const [slotsText, setSlotsText] = useState(String(maxConcurrentSlots));
  const [saving, setSaving] = useState(false);
  const usageScan = useOrchestrationStore((s) => s.usageScan);
  const [scanDir, setScanDir] = useState(usageScan?.directory ?? "");
  const scanning = usageScan?.phase === "running" || usageScan?.phase === "cancelling";
  const [proxyMode, setProxyMode] = useState<PricingProxyMode>(initialRoute.proxyMode);
  const [customProxyUrl, setCustomProxyUrl] = useState(initialRoute.proxyUrl);
  const [endpointUrl, setEndpointUrl] = useState(initialRoute.endpointUrl);
  const [refreshingPricing, setRefreshingPricing] = useState(false);

  const connected = useOrchestrationStore((s) => s.connected);
  const generation = useOrchestrationStore((s) => s.generation);
  const main = useOrchestrationStore((s) => s.windowLabel === "main");
  const scanUsageDirectory = useOrchestrationStore((s) => s.scanUsageDirectory);
  const cancelUsageScan = useOrchestrationStore((s) => s.cancelUsageScan);
  const refreshUsagePricing = useOrchestrationStore((s) => s.refreshUsagePricing);
  const parsedSlots = Number(slotsText);
  const valid = Number.isInteger(parsedSlots) && parsedSlots >= 1 && parsedSlots <= 16;
  const customProxyInvalid = proxyMode === "custom" && !customProxyUrl.trim();

  const handleSave = async () => {
    if (!valid || saving || !connected) return;
    setSaving(true);
    try {
      await onSave(parsedSlots);
    } finally {
      setSaving(false);
    }
  };

  const handleScan = () => {
    if (!scanDir.trim() || scanning || !connected) return;
    void scanUsageDirectory(scanDir);
  };

  const handleRefreshPricing = async () => {
    if (!connected || refreshingPricing || customProxyInvalid) return;
    savePricingRoute({ proxyMode, proxyUrl: customProxyUrl.trim(), endpointUrl: endpointUrl.trim() });
    setRefreshingPricing(true);
    try {
      await refreshUsagePricing({
        proxyMode,
        proxyUrl: proxyMode === "custom" ? customProxyUrl.trim() : undefined,
        endpointUrl: endpointUrl.trim(),
      });
    } finally {
      setRefreshingPricing(false);
    }
  };

  return (
    <Modal
      title={t("orchestration.settingsTitle")}
      testId="fleet-settings-modal"
      initialFocus='[data-testid="fleet-settings-slots-input"]'
      closeLabel={t("orchestration.settingsClose")}
      onCancel={() => { if (!saving) onClose(); }}
      footer={
        <div className="flex justify-end gap-2">
          <Button disabled={saving} onClick={onClose}>{t("orchestration.settingsClose")}</Button>
          <Button
            variant="primary"
            data-testid="fleet-settings-save"
            busy={saving}
            disabled={!valid || !connected}
            onClick={() => void handleSave()}
          >
            {t("orchestration.settingsSave")}
          </Button>
        </div>
      }
    >
      <div className="space-y-4 text-xs">
        <div>
          <label className="block mb-1 font-medium text-[var(--taomni-text)]" htmlFor="fleet-slots-input">
            {t("orchestration.settingsSlotsLabel")}
          </label>
          <input
            id="fleet-slots-input"
            data-testid="fleet-settings-slots-input"
            type="number"
            min={1}
            max={16}
            aria-invalid={!valid}
            disabled={saving}
            value={slotsText}
            onChange={(e) => setSlotsText(e.target.value)}
            className="w-28 rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2 py-1.5 text-xs text-[var(--taomni-text)]"
          />
          {!valid && <p role="alert">{t("orchestration.invalidSlots")}</p>}
          <p className="mt-1.5 text-[var(--taomni-text-muted)]">{t("orchestration.settingsSlotsHint")}</p>
        </div>

        <div className="border-t border-[var(--taomni-card-border)] pt-3 space-y-2">
          <div className="font-medium text-[var(--taomni-text)]">{t("orchestration.usageScanTitle")}</div>
          <p className="text-[var(--taomni-text-muted)]">{t("orchestration.usageScanHint")}</p>
          <div className="flex flex-wrap items-center gap-2">
            <input
              data-testid="fleet-settings-scan-dir"
              type="text"
              value={scanning ? usageScan.directory : scanDir}
              readOnly={scanning}
              autoComplete="off"
              spellCheck={false}
              onChange={(e) => setScanDir(e.target.value)}
              placeholder={t("orchestration.usageScanPathPlaceholder")}
              aria-label={t("orchestration.usageScanTitle")}
              className="flex-1 min-w-0 rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2 py-1.5 text-xs text-[var(--taomni-text)] taomni-mono"
            />
            <Button
              data-testid="fleet-settings-scan-run"
              busy={scanning}
              disabled={!scanDir.trim() || !connected}
              onClick={handleScan}
            >
              {t("orchestration.usageScanRun")}
            </Button>
            {scanning && (
              <Button
                data-testid="fleet-settings-scan-cancel"
                busy={usageScan.phase === "cancelling"}
                onClick={() => void cancelUsageScan()}
              >
                {t("orchestration.usageScanCancel")}
              </Button>
            )}
          </div>
          {scanning && (
            <p role="status" className="text-[var(--taomni-text-muted)]">
              {t(usageScan.phase === "cancelling" ? "orchestration.usageScanCancelling" : "orchestration.usageScanRunning")}
            </p>
          )}
          {usageScan?.cancelFailed && (
            <p role="alert" className="text-[var(--taomni-danger-text)]">{t("orchestration.usageScanCancelFailed")}</p>
          )}
          {usageScan?.phase === "failed" && (
            <p role="alert" data-testid="fleet-settings-scan-status" className="text-[var(--taomni-danger-text)]">
              {t("orchestration.usageScanFailed")}
            </p>
          )}
          {usageScan?.report && (
            <p role="status" data-testid="fleet-settings-scan-status"
              className={usageScan.report.cancelled ? "text-[var(--taomni-text-muted)]" : "text-[var(--taomni-success-text)]"}>
              {t(usageScan.report.cancelled ? "orchestration.usageScanCancelled" : "orchestration.usageScanDone", {
                files: usageScan.report.filesScanned,
                records: usageScan.report.recordsUpserted,
              })}
            </p>
          )}
        </div>

        <div className="border-t border-[var(--taomni-card-border)] pt-3 space-y-2">
          <div className="font-medium text-[var(--taomni-text)]">{t("orchestration.usageProxyMode")}</div>
          <div className="flex flex-wrap items-center gap-2">
            <select
              aria-label={t("orchestration.usageProxyMode")}
              data-testid="fleet-settings-pricing-route"
              value={proxyMode}
              onChange={(e) => {
                const next = e.target.value as PricingProxyMode;
                setProxyMode(next);
                savePricingRoute({ proxyMode: next, proxyUrl: customProxyUrl, endpointUrl });
              }}
              className="rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2 py-1 text-xs text-[var(--taomni-text)]"
            >
              <option value="settings">{t("orchestration.usageProxySettings")}</option>
              <option value="custom">{t("orchestration.usageProxyCustom")}</option>
              <option value="direct">{t("orchestration.usageProxyDirect")}</option>
            </select>
            <Button
              data-testid="fleet-settings-pricing-refresh"
              busy={refreshingPricing}
              disabled={!connected || customProxyInvalid}
              onClick={() => void handleRefreshPricing()}
            >
              {t("orchestration.usagePricingRefresh")}
            </Button>
          </div>
          {proxyMode === "custom" && (
            <input
              data-testid="fleet-settings-pricing-proxy-url"
              type="text"
              value={customProxyUrl}
              onChange={(e) => {
                setCustomProxyUrl(e.target.value);
                savePricingRoute({ proxyMode, proxyUrl: e.target.value, endpointUrl });
              }}
              placeholder={t("orchestration.usageProxyUrlPlaceholder")}
              aria-label={t("orchestration.usageProxyCustom")}
              className="w-full rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2 py-1.5 text-xs text-[var(--taomni-text)]"
            />
          )}
          <input
            data-testid="fleet-settings-pricing-endpoint"
            type="text"
            value={endpointUrl}
            onChange={(e) => {
              setEndpointUrl(e.target.value);
              savePricingRoute({ proxyMode, proxyUrl: customProxyUrl, endpointUrl: e.target.value });
            }}
            placeholder={t("orchestration.usageEndpointPlaceholder")}
            aria-label={t("orchestration.usageEndpointPlaceholder")}
            className="w-full rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2 py-1.5 text-xs text-[var(--taomni-text)]"
          />
        </div>

        <FleetProviderAccounts disabled={saving} />
        {connected && main && generation && <FleetCliSection key={generation} generation={generation} disabled={saving} />}
        <FleetP3ControlsSection />
        <FleetMobileDevicesSection />
      </div>
    </Modal>
  );
}
