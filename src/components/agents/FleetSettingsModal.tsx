import { useState } from "react";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useT } from "../../lib/i18n";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";

interface FleetSettingsModalProps {
  maxConcurrentSlots: number;
  onClose: () => void;
  onSave: (slots: number) => Promise<boolean>;
}

export function FleetSettingsModal({ maxConcurrentSlots, onClose, onSave }: FleetSettingsModalProps) {
  const t = useT();
  const [slotsText, setSlotsText] = useState(String(maxConcurrentSlots));
  const [saving, setSaving] = useState(false);
  const [scanDir, setScanDir] = useState("");
  const [scanStatus, setScanStatus] = useState<string | null>(null);
  const [scanning, setScanning] = useState(false);
  const [directPricing, setDirectPricing] = useState(false);

  const connected = useOrchestrationStore((s) => s.connected);
  const scanUsageDirectory = useOrchestrationStore((s) => s.scanUsageDirectory);
  const refreshUsagePricing = useOrchestrationStore((s) => s.refreshUsagePricing);
  const parsedSlots = Number(slotsText);
  const valid = Number.isInteger(parsedSlots) && parsedSlots >= 1 && parsedSlots <= 16;

  const handleSave = async () => {
    if (!valid || saving || !connected) return;
    setSaving(true);
    try {
      await onSave(parsedSlots);
    } finally {
      setSaving(false);
    }
  };

  const handleScan = async () => {
    if (!scanDir.trim() || scanning || !connected) return;
    setScanning(true);
    setScanStatus(null);
    try {
      const report = await scanUsageDirectory(scanDir);
      if (report) {
        setScanStatus(
          t("orchestration.usageScanDone", {
            files: report.filesScanned,
            records: report.recordsImported,
          }),
        );
      }
    } finally {
      setScanning(false);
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
          <div className="flex items-center gap-2">
            <input
              data-testid="fleet-settings-scan-dir"
              type="text"
              value={scanDir}
              onChange={(e) => setScanDir(e.target.value)}
              placeholder={t("orchestration.usageScanPathPlaceholder")}
              aria-label={t("orchestration.usageScanTitle")}
              className="flex-1 rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2 py-1.5 text-xs text-[var(--taomni-text)]"
            />
            <Button
              data-testid="fleet-settings-scan-run"
              busy={scanning}
              disabled={!scanDir.trim() || !connected}
              onClick={() => void handleScan()}
            >
              {t("orchestration.usageScanRun")}
            </Button>
          </div>
          {scanStatus && (
            <p role="status" data-testid="fleet-settings-scan-status" className="text-[var(--taomni-success-text)]">
              {scanStatus}
            </p>
          )}
        </div>

        <div className="border-t border-[var(--taomni-card-border)] pt-3 space-y-2">
          <div className="font-medium text-[var(--taomni-text)]">{t("orchestration.usageProxyMode")}</div>
          <div className="flex flex-wrap items-center gap-2">
            <select
              aria-label={t("orchestration.usageProxyMode")}
              data-testid="fleet-settings-pricing-route"
              value={directPricing ? "direct" : "settings"}
              onChange={(e) => setDirectPricing(e.target.value === "direct")}
              className="rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2 py-1 text-xs text-[var(--taomni-text)]"
            >
              <option value="settings">{t("orchestration.usageProxySettings")}</option>
              <option value="direct">{t("orchestration.usageProxyDirect")}</option>
            </select>
            <Button
              data-testid="fleet-settings-pricing-refresh"
              disabled={!connected}
              onClick={() => void refreshUsagePricing({ directMode: directPricing })}
            >
              {t("orchestration.usagePricingRefresh")}
            </Button>
          </div>
        </div>
      </div>
    </Modal>
  );
}
