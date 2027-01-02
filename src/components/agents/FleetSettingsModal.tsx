import { OwnerFileGroup } from "./OwnerFileReviewScope";
import { useSlotLimitEditor } from "./useSlotLimitEditor";
import type { SlotReview } from "../../lib/orchestration/slotReview";
import { FleetModelArtifacts } from "./FleetModelArtifacts";
import { FleetLocalOcr } from "./FleetLocalOcr";
import { FleetLocalVoice } from "./FleetLocalVoice";
import { FleetWorkbook } from "./FleetWorkbook";
import { FleetWordTable } from "./FleetWordTable";
import { FleetCsvRange } from "./FleetCsvRange";
import { FleetFilePair } from "./FleetFilePair";
import { FleetWslInventory } from "./FleetWslInventory";
import { FleetSerialInventory } from "./FleetSerialInventory";
import { FleetInterfaceSummary } from "./FleetInterfaceSummary";
import { FleetUsageImport } from "./FleetUsageImport";
import { FleetPricingRoute } from "./FleetPricingRoute";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useT } from "../../lib/i18n";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";
import { FleetProviderAccounts } from "./FleetProviderAccounts";
import { FleetCliSection } from "./FleetCliSection";
import { FleetMobileDevicesSection } from "./FleetMobileDevicesSection";
import { FleetP3ControlsSection } from "./FleetP3ControlsSection";

interface FleetSettingsModalProps {
  maxConcurrentSlots: number;
  onClose: () => void;
  onSave: (slots: number, original: SlotReview) => Promise<boolean>;
}

export function FleetSettingsModal({ maxConcurrentSlots, onClose, onSave }: FleetSettingsModalProps) {
  const t = useT();
  const { busy: saving, savingLimit, canSave, editor, save } = useSlotLimitEditor(maxConcurrentSlots, onSave);
  const connected = useOrchestrationStore((s) => s.connected);
  const generation = useOrchestrationStore((s) => s.generation);
  const main = useOrchestrationStore((s) => s.windowLabel === "main");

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
            busy={savingLimit}
            disabled={!canSave}
            onClick={() => void save()}
          >
            {t("orchestration.settingsSave")}
          </Button>
        </div>
      }
    >
      <div className="space-y-4 text-xs">
        {editor}

        <FleetUsageImport />
        {generation && <FleetModelArtifacts generation={generation} disabled={saving} />}

        <FleetPricingRoute />

        {connected && main && generation && <FleetLocalOcr key={"ocr-" + generation} generation={generation} disabled={saving} />}
        {connected && main && generation && <FleetLocalVoice key={"speech-" + generation} generation={generation} disabled={saving} />}
        <OwnerFileGroup>
          {connected && main && generation && <FleetWorkbook key={"sheet-" + generation} generation={generation} disabled={saving} />}
          {connected && main && generation && <FleetWordTable key={"word-table-" + generation} generation={generation} disabled={saving} />}
          {connected && main && generation && <FleetCsvRange key={"csv-" + generation} generation={generation} disabled={saving} />}
          {connected && main && generation && <FleetFilePair key={"files-" + generation} generation={generation} disabled={saving} />}
        </OwnerFileGroup>
        {connected && main && generation && <FleetWslInventory key={"wsl-" + generation} generation={generation} disabled={saving} />}
        {connected && main && generation && <FleetSerialInventory key={"serial-" + generation} generation={generation} disabled={saving} />}
        {connected && main && generation && <FleetInterfaceSummary key={"interfaces-" + generation} generation={generation} disabled={saving} />}
        <FleetProviderAccounts disabled={saving} />
        <FleetCliSection generation={generation} disabled={saving} />
        <FleetP3ControlsSection />
        <FleetMobileDevicesSection />
      </div>
    </Modal>
  );
}
