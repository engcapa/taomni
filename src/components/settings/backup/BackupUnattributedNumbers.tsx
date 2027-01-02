// Instructions only. Both original identifiers and all reported rows stay
// outside this page. The checklist resets with the owner's evidence.
import { useState } from "react";
import { useT } from "../../../lib/i18n";

const outcomes = {
  private: "orchestration.unattributedPrivateStop",
  shared: "orchestration.unattributedSharedStop",
  blocked: "orchestration.unattributedBlockedStop",
  unknown: "orchestration.unattributedConflictStop",
} as const;

export function BackupUnattributedNumbers() {
  const t = useT();
  const [evidence, setEvidence] = useState("");
  return <>
    <p className="text-ui-warning">{t("orchestration.unattributedPreserve")}</p>
    <p className="break-words">{t("orchestration.unattributedBounds")}</p>
    <label className="block">{t("orchestration.unattributedEvidence")}
      <select className="taomni-input w-full" data-testid="backup-retained-unattributed-evidence"
        value={evidence} onChange={(event) => setEvidence(event.currentTarget.value || "unknown")}>
        <option value="" disabled>{t("orchestration.retainedChoose")}</option>
        <option value="verified">{t("orchestration.unattributedVerified")}</option>
        <option value="changed">{t("orchestration.unattributedChanged")}</option>
        <option value="writable">{t("orchestration.retainedWritable")}</option>
        <option value="unknown">{t("orchestration.retainedUnsure")}</option>
      </select>
    </label>
    {evidence === "verified" ? <Inventory /> : evidence && (
      <p role="alert" className="text-ui-warning">{t("orchestration.unattributedEvidenceStop")}</p>
    )}
  </>;
}

function Inventory() {
  const t = useT();
  const [result, setResult] = useState<keyof typeof outcomes>();
  return <>
    {!result && <>
      <p className="break-words">{t("orchestration.unattributedOffline")}</p>
      <code className="block select-text whitespace-pre-wrap break-all" data-testid="backup-retained-unattributed-command">
        {'taomni-cli orchestration profile-privacy --unattributed-numbered-files --restore-id "<independent-restore-id>" --original-generation "<independent-generation>" --verified-independent-identifiers --numbered-only-before-inspection --profile-dir "<original-profile>" --json'}
      </code>
    </>}
    <p className="break-words">{t("orchestration.unattributedReply")}</p>
    <p className="break-words">{t("orchestration.unattributedRows")}</p>
    <label className="block">{t("orchestration.unattributedResult")}
      <select className="taomni-input w-full" data-testid="backup-retained-unattributed-result"
        value={result ?? ""} onChange={(event) => {
          const key = event.currentTarget.value;
          setResult(Object.hasOwn(outcomes, key) ? key as keyof typeof outcomes : "unknown");
        }}>
        <option value="" disabled>{t("orchestration.retainedChoose")}</option>
        <option value="private">{t("orchestration.unattributedPrivate")}</option>
        <option value="shared">{t("orchestration.unattributedShared")}</option>
        <option value="blocked">{t("orchestration.unattributedBlocked")}</option>
        <option value="unknown">{t("orchestration.retainedConflict")}</option>
      </select>
    </label>
    {result && <p data-testid="backup-retained-unattributed-outcome" className="text-ui-warning break-words"
      role={result === "private" ? "status" : "alert"}>{t(outcomes[result])}</p>}
  </>;
}
