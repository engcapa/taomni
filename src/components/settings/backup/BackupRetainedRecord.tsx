// Instructions only. Keep the operator's evidence, profile path and actual
// CLI output outside the settings page and outside the live comparison.
import { useState } from "react";
import { BackupRetainedMemberRecord } from "./BackupRetainedMemberRecord";
import { useT } from "../../../lib/i18n";

const outcomes = {
  matched: "orchestration.retainedRecordMatched",
  terminal: "orchestration.retainedStreamStop",
  stream: "orchestration.retainedRecordUnreadable",
  digest: "orchestration.retainedRecordConflict",
  generation: "orchestration.retainedRecordConflict",
  layout: "orchestration.retainedRecordUnsupported",
  unknown: "orchestration.retainedResultStop",
} as const;

export function BackupRetainedRecord() {
  const t = useT();
  const [evidence, setEvidence] = useState("");
  return <>
    <p>{t("orchestration.retainedRecordOnly")}</p>
    <label className="block">{t("orchestration.retainedGeneration")}
      <select className="taomni-input w-full" data-testid="backup-retained-generation"
        value={evidence} onChange={(event) => setEvidence(event.currentTarget.value || "unknown")}>
        <option value="" disabled>{t("orchestration.retainedChoose")}</option>
        <option value="independent">{t("orchestration.retainedGenerationKnown")}</option>
        <option value="derived">{t("orchestration.retainedGenerationDerived")}</option>
        <option value="unknown">{t("orchestration.retainedUnsure")}</option>
      </select>
    </label>
    {evidence === "independent" ? <RecordComparison /> : evidence && (
      <p role="alert" className="text-ui-warning">{t("orchestration.retainedGenerationStop")}</p>
    )}
  </>;
}

function RecordComparison() {
  const t = useT();
  const [result, setResult] = useState<keyof typeof outcomes>();
  return <>
    {!result && <>
      <p>{t("orchestration.retainedOffline")}</p>
      <code className="block select-text whitespace-pre-wrap break-all" data-testid="backup-retained-record">
        {'taomni-cli orchestration profile-privacy --agent-retained-record --original-journal-stdin --commit-sha256 "<independent-digest>" --original-generation "<independent-generation>" --verified-independent-record --json'}
      </code>
    </>}
    <p className="break-words">{t("orchestration.retainedRecordReply")}</p>
    <p>{t("orchestration.retainedRecordRows")}</p>
    <label className="block">{t("orchestration.retainedRecordResult")}
      <select className="taomni-input w-full" data-testid="backup-retained-record-result"
        value={result ?? ""} onChange={(event) => {
          const key = event.currentTarget.value;
          setResult(Object.hasOwn(outcomes, key) ? key as keyof typeof outcomes : "unknown");
        }}>
        <option value="" disabled>{t("orchestration.retainedChoose")}</option>
        <option value="matched">{t("orchestration.retainedRecordAgrees")}</option>
        <option value="terminal">{t("orchestration.retainedStream")}</option>
        <option value="stream">{t("orchestration.retainedRecordInvalidCode")}</option>
        <option value="digest">{t("orchestration.retainedRecordDigestCode")}</option>
        <option value="generation">{t("orchestration.retainedRecordGenerationCode")}</option>
        <option value="layout">{t("orchestration.retainedRecordLayoutCode")}</option>
        <option value="unknown">{t("orchestration.retainedConflict")}</option>
      </select>
    </label>
    {result && <p data-testid="backup-retained-record-outcome" className="text-ui-warning"
      role={result === "matched" ? "status" : "alert"}>{t(outcomes[result])}</p>}
    {result === "matched" && <BackupRetainedMemberRecord />}
  </>;
}
