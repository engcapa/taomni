import { useT } from "../../lib/i18n";

export function FleetStartupIssue({ error }: { error: string }) {
  const t = useT();
  switch (error) {
    case "orch.error.windowsProfileReview":
      return <div data-testid="fleet-profile-help" className="space-y-1">
        <p>{t("orchestration.windowsProfileReview")}</p>
        <code className="select-text break-all">{'taomni-cli orchestration profile-privacy --profile-dir "<data-directory>" --json'}</code>
        <p>{t("orchestration.windowsProfileApproval")}</p>
        <p>{t("orchestration.windowsProfileRoot")}</p>
        <p>{t("orchestration.windowsProfileStop")}</p>
        <p>{t("orchestration.windowsLeaseReview")}</p>
        <p>{t("orchestration.windowsSafetyCopyOptional")}</p>
      </div>;
    case "orch.error.acpDocumentDenied":
      return t("orchestration.acpFileDenied");
    case "orch.error.acpDocumentChanged":
      return t("orchestration.acpFileChanged");
    case "orch.error.acpUnsynchronized":
      return t("orchestration.acpPlanUnknown");
    case "orch.error.delegatePlanChanged":
      return t("orchestration.delegateStale");
    case "orch.error.branchListReceiptMissing":
      return t("orchestration.branchesMissing");
    case "orch.error.inputRejected":
      return t("orchestration.inputFailed");
    case "orch.error.inputReceiptMissing":
      return t("orchestration.inputUnknown");
    case "orch.error.directoryReceiptMissing":
      return t("orchestration.directoryMissing");
    case "orch.error.delegateReceiptMissing":
      return t("orchestration.delegateMissing");
    case "orch.error.writerBusy":
      return t("orchestration.fleetWriterBusy");
    case "orch.error.ipcUnavailable":
      return t("orchestration.fleetIpcUnavailable");
    case "orch.error.runtimeUnavailable":
      return t("orchestration.fleetUnavailable");
    case "orch.error.pricingRefreshSuperseded":
      return t("orchestration.usagePricingSuperseded");
    default:
      return error;
  }
}
