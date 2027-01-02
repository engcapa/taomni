// The guide collects choices only. Digest bytes, filenames supplied by the
// operator and CLI output stay outside the renderer.
import { useState } from "react";
import { useT } from "../../../lib/i18n";
import { BackupRetainedPrimary } from "./BackupRetainedPrimary";
import { BackupRetainedMissing } from "./BackupRetainedMissing";

const outcomes = {
  matched: "orchestration.retainedMemberMatched",
  terminal: "orchestration.retainedMemberStreamStop",
  header: "orchestration.retainedMemberStreamStop",
  journal: "orchestration.retainedMemberJournalStop",
  selection: "orchestration.retainedMemberSelectionStop",
  digest: "orchestration.retainedMemberDigestStop",
  unknown: "orchestration.retainedResultStop",
} as const;

export function BackupRetainedMemberRecord() {
  const t = useT();
  const [mode, setMode] = useState("single");
  return <>
    <label className="block">{t("orchestration.missingRecordsMode")}
      <select className="taomni-input w-full" data-testid="backup-retained-member-mode" value={mode}
        onChange={(event) => setMode(event.currentTarget.value)}>
        <option value="single">{t("orchestration.missingRecordsSingle")}</option>
        <option value="multiple">{t("orchestration.missingRecordsMultiple")}</option>
      </select>
    </label>
    {mode === "single" ? <SingleRecord /> : mode === "multiple" ? <BackupRetainedMissing />
      : <p role="alert" className="text-ui-warning">{t("orchestration.missingRecordsEvidenceStop")}</p>}
  </>;
}

function SingleRecord() {
  const t = useT();
  const [source, setSource] = useState("");
  return <>
    <label className="block">{t("orchestration.retainedMemberEvidence")}
      <select className="taomni-input w-full" data-testid="backup-retained-member-evidence"
        value={source} onChange={(event) => setSource(event.currentTarget.value || "unknown")}>
        <option value="" disabled>{t("orchestration.retainedChoose")}</option>
        <option value="independent">{t("orchestration.retainedMemberIndependent")}</option>
        <option value="derived">{t("orchestration.retainedMemberDerived")}</option>
        <option value="unknown">{t("orchestration.retainedUnsure")}</option>
      </select>
    </label>
    {source === "independent" ? <CompareMember /> : source && (
      <p role="alert" className="text-ui-warning">{t("orchestration.retainedMemberEvidenceStop")}</p>
    )}
  </>;
}

function CompareMember() {
  const t = useT();
  const [result, setResult] = useState<keyof typeof outcomes>();
  return <>
    {!result && <>
      <p>{t("orchestration.retainedMemberPosition")}</p>
      <p>{t("orchestration.retainedMemberInput")}</p>
      <p>{t("orchestration.retainedMemberPrivacy")}</p>
      <code className="block select-text whitespace-pre-wrap break-all" data-testid="backup-retained-member-command">
        {'taomni-cli orchestration profile-privacy --agent-retained-member-record --member-digest-and-journal-stdin --commit-sha256 "<independent-commit-digest>" --original-generation "<independent-generation>" --restore-id "<original-id>" --ordinal "<original-number>" --agent-file "<agent-name>" --verified-independent-record --verified-member-record --json'}
      </code>
    </>}
    <p className="break-words">{t("orchestration.retainedMemberReply")}</p>
    <label className="block">{t("orchestration.retainedMemberResult")}
      <select className="taomni-input w-full" data-testid="backup-retained-member-result"
        value={result ?? ""} onChange={(event) => {
          const key = event.currentTarget.value;
          setResult(Object.hasOwn(outcomes, key) ? key as keyof typeof outcomes : "unknown");
        }}>
        <option value="" disabled>{t("orchestration.retainedChoose")}</option>
        <option value="matched">{t("orchestration.retainedMemberAgrees")}</option>
        <option value="terminal">{t("orchestration.retainedMemberStreamCode")}</option>
        <option value="header">{t("orchestration.retainedMemberHeaderCode")}</option>
        <option value="journal">{t("orchestration.retainedMemberJournalCode")}</option>
        <option value="selection">{t("orchestration.retainedMemberSelectionCode")}</option>
        <option value="digest">{t("orchestration.retainedMemberDigestCode")}</option>
        <option value="unknown">{t("orchestration.retainedConflict")}</option>
      </select>
    </label>
    {result && <p data-testid="backup-retained-member-outcome" className="text-ui-warning"
      role={result === "matched" ? "status" : "alert"}>{t(outcomes[result])}</p>}
    {result === "matched" && <BackupRetainedPrimary />}
  </>;
}
