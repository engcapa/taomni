// A separate, opt-in check after the offline record comparison. Only
// predefined choices enter the component. The command is never executed.
import { useState } from "react";
import { useT } from "../../../lib/i18n";

type Slot = "0" | "4";

export function BackupRetainedPrimary() {
  const t = useT();
  const [slot, setSlot] = useState("");
  return <section className="space-y-2 border-t border-[var(--taomni-card-border)] pt-2">
    <h4 className="font-medium">{t("orchestration.retainedPrimaryTitle")}</h4>
    <p className="text-ui-warning">{t("orchestration.retainedPrimaryPreserve")}</p>
    <label className="block">{t("orchestration.retainedPrimarySlot")}
      <select className="taomni-input w-full" data-testid="backup-retained-primary-slot"
        value={slot} onChange={(event) => setSlot(event.currentTarget.value || "unknown")}>
        <option value="" disabled>{t("orchestration.retainedChoose")}</option>
        <option value="0">{t("orchestration.retainedPrimaryZero")}</option>
        <option value="4">{t("orchestration.retainedPrimaryFour")}</option>
        <option value="other">{t("orchestration.retainedPrimaryOther")}</option>
        <option value="unknown">{t("orchestration.retainedUnsure")}</option>
      </select>
    </label>
    {slot === "0" || slot === "4" ? <OriginalScene key={slot} slot={slot} /> : slot && (
      <p role="alert" className="text-ui-warning">{t("orchestration.retainedPrimarySlotStop")}</p>
    )}
  </section>;
}

function OriginalScene({ slot }: { slot: Slot }) {
  const t = useT();
  const [scene, setScene] = useState("");
  return <>
    <label className="block">{t("orchestration.retainedPrimaryScene")}
      <select className="taomni-input w-full" data-testid="backup-retained-primary-scene"
        value={scene} onChange={(event) => setScene(event.currentTarget.value || "unknown")}>
        <option value="" disabled>{t("orchestration.retainedChoose")}</option>
        <option value="missing">{t("orchestration.retainedPrimaryAlreadyMissing")}</option>
        <option value="present">{t("orchestration.retainedPrimaryPresent")}</option>
        <option value="additional">{t("orchestration.retainedPrimaryAdditional")}</option>
        <option value="changed">{t("orchestration.retainedPrimaryChanged")}</option>
        <option value="unknown">{t("orchestration.retainedUnsure")}</option>
      </select>
    </label>
    {scene === "missing" ? <PublishedCopy slot={slot} /> : scene && (
      <p role="alert" className="text-ui-warning">{t("orchestration.retainedPrimarySceneStop")}</p>
    )}
  </>;
}

const outcomes = {
  matched: "orchestration.retainedPrimaryMatched",
  invalid: "orchestration.retainedPrimaryInvalidStop",
  windows: "orchestration.retainedPrimaryWindowsStop",
  stream: "orchestration.retainedMemberStreamStop",
  blocked: "orchestration.retainedPrimaryCheckStop",
  unknown: "orchestration.retainedResultStop",
} as const;

function PublishedCopy({ slot }: { slot: Slot }) {
  const t = useT();
  const [result, setResult] = useState<keyof typeof outcomes>();
  return <>
    {!result && <>
      <p>{t("orchestration.retainedPrimaryOffline")}</p>
      <p>{t("orchestration.retainedMemberInput")}</p>
      <p>{t("orchestration.retainedMemberPrivacy")}</p>
      <code className="block select-text whitespace-pre-wrap break-all" data-testid="backup-retained-primary-command">
        {`taomni-cli orchestration profile-privacy --agent-retained-published-primary --member-digest-and-journal-stdin --commit-sha256 "<independent-commit-digest>" --original-generation "<independent-generation>" --restore-id "<original-id>" --ordinal ${slot} --agent-file "orchestration.db" --verified-independent-record --verified-member-record --numbered-primary-already-missing --profile-dir "<original-profile-dir>" --json`}
      </code>
    </>}
    <p className="break-words">{t("orchestration.retainedPrimaryReply")}</p>
    <p>{t("orchestration.retainedPrimaryMember", { slot })}</p>
    <label className="block">{t("orchestration.retainedPrimaryResult")}
      <select className="taomni-input w-full" data-testid="backup-retained-primary-result"
        value={result ?? ""} onChange={(event) => {
          const key = event.currentTarget.value;
          setResult(Object.hasOwn(outcomes, key) ? key as keyof typeof outcomes : "unknown");
        }}>
        <option value="" disabled>{t("orchestration.retainedChoose")}</option>
        <option value="matched">{t("orchestration.retainedPrimaryAgrees")}</option>
        <option value="invalid">{t("orchestration.retainedPrimaryInvalid")}</option>
        <option value="windows">{t("orchestration.retainedPrimaryWindows")}</option>
        <option value="stream">{t("orchestration.retainedMemberStreamCode")}</option>
        <option value="blocked">{t("orchestration.retainedPrimaryFailed")}</option>
        <option value="unknown">{t("orchestration.retainedConflict")}</option>
      </select>
    </label>
    {result && <p data-testid="backup-retained-primary-outcome" className="text-ui-warning"
      role={result === "matched" ? "status" : "alert"}>{t(outcomes[result])}</p>}
  </>;
}
