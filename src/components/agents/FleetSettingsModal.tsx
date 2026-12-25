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

  const connected = useOrchestrationStore((s) => s.connected);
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
      <div className="space-y-3 text-xs">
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
      </div>
    </Modal>
  );
}
