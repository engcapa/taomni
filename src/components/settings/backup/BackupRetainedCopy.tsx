// An offline template only. Neither the journal nor the separate copy
// (or any path, digest or size) enters the settings view.
import { useState } from "react";
import { useT } from "../../../lib/i18n";
import { BackupRetainedPrimary } from "./BackupRetainedPrimary";
import { retainedAgentRoles } from "./retainedAgentRoles";

const slots = [0, 4].flatMap((start) => retainedAgentRoles.map(([, name], offset) => ({
  ordinal: start + offset, name,
})));

function choice(input: HTMLSelectElement) {
  return input.selectedIndex < 0 ? "unknown" : input.value;
}

function Outcome({ message, matched = false }: { message: string; matched?: boolean }) {
  return <p role={matched ? "status" : "alert"} className="text-ui-warning"
    data-testid="backup-retained-copy-outcome">{message}</p>;
}

export function BackupRetainedCopy() {
  const t = useT();
  const [evidence, setEvidence] = useState("");
  return <>
    <label className="block">{t("orchestration.retainedCopyEvidence")}
      <select className="taomni-input w-full" data-testid="backup-retained-copy-evidence" value={evidence}
        onChange={(event) => setEvidence(choice(event.currentTarget))}>
        <option value="">{t("orchestration.retainedCopySkip")}</option>
        <option value="independent">{t("orchestration.retainedCopyIndependent")}</option>
        <option value="derived">{t("orchestration.retainedCopyDerived")}</option>
        <option value="live">{t("orchestration.retainedCopyLive")}</option>
        <option value="unknown">{t("orchestration.retainedUnsure")}</option>
      </select>
    </label>
    {evidence === "" ? <BackupRetainedPrimary /> : evidence === "independent" ? <SelectCopy />
      : <Outcome message={t("orchestration.retainedCopyEvidenceStop")} />}
  </>;
}

function SelectCopy() {
  const t = useT();
  const [slot, setSlot] = useState("");
  const member = slots.find(({ ordinal }) => String(ordinal) === slot);
  return <section className="space-y-2 border-t border-[var(--taomni-card-border)] pt-2">
    <h4 className="font-medium">{t("orchestration.retainedCopyTitle")}</h4>
    <p className="text-ui-warning">{t("orchestration.retainedCopyScope")}</p>
    <p>{t("orchestration.retainedMemberPosition")}</p>
    <label className="block">{t("orchestration.retainedCopySlot")}
      <select className="taomni-input w-full" data-testid="backup-retained-copy-slot"
        value={slot} onChange={(event) => setSlot(choice(event.currentTarget) || "unknown")}>
        <option value="" disabled>{t("orchestration.retainedChoose")}</option>
        {slots.map(({ ordinal, name }) => <option key={ordinal} value={ordinal}>{ordinal} · {name}</option>)}
        <option value="gap">{t("orchestration.retainedCopyGap")}</option>
        <option value="unknown">{t("orchestration.retainedUnsure")}</option>
      </select>
    </label>
    {member ? <Compare key={member.ordinal} {...member} />
      : slot && <Outcome message={t("orchestration.retainedCopySlotStop")} />}
  </section>;
}

const failures = {
  invalid: ["INVALID_INPUT", "orchestration.retainedPrimaryInvalidStop"],
  windows: ["WINDOWS_REQUIRED", "orchestration.retainedPrimaryWindowsStop"],
  terminal: ["RETAINED_COPY_STREAM_REQUIRED", "orchestration.retainedCopyStreamStop"],
  stream: ["RETAINED_COPY_STREAM_INVALID", "orchestration.retainedCopyStreamStop"],
  evidence: ["RETAINED_COPY_EVIDENCE_FAILED", "orchestration.retainedCopyRecordStop"],
  content: ["RETAINED_COPY_CONTENT_FAILED", "orchestration.retainedCopyContentStop"],
} as const;

function Compare({ ordinal, name }: typeof slots[number]) {
  const t = useT();
  const [result, setResult] = useState("");
  const companion = name !== retainedAgentRoles[0][1];
  const success = result === "matched" || (companion && result === "empty");
  const error = Object.hasOwn(failures, result) ? failures[result as keyof typeof failures][1]
    : "orchestration.retainedResultStop";
  return <>
    {!result && <>
      <p>{t("orchestration.retainedCopyOffline")}</p>
      <p>{t("orchestration.retainedCopyHeader")}</p>
      <p>{t("orchestration.retainedCopyBody")}</p>
      <code className="block select-text whitespace-pre-wrap break-all" data-testid="backup-retained-copy-command">
        {`taomni-cli orchestration profile-privacy --agent-retained-member-copy --member-copy-stdin --commit-sha256 "<independent-commit-digest>" --original-generation "<independent-generation>" --restore-id "<original-id>" --ordinal ${ordinal} --agent-file "${name}" --verified-independent-record --verified-member-record --verified-member-size --json`}
      </code>
    </>}
    <p className="break-words">{t("orchestration.retainedCopyReply")}</p>
    <p className="break-all">{t("orchestration.retainedCopyMember", { slot: ordinal, name })}</p>
    <label className="block">{t("orchestration.retainedCopyResult")}
      <select className="taomni-input w-full" data-testid="backup-retained-copy-result" value={result}
        onChange={(event) => setResult(choice(event.currentTarget) || "unknown")}>
        <option value="" disabled>{t("orchestration.retainedChoose")}</option>
        <option value="matched">{t("orchestration.retainedCopyMatched")}</option>
        {companion && <option value="empty">{t("orchestration.retainedCopyEmpty")}</option>}
        {Object.entries(failures).map(([value, [code]]) => <option key={value} value={value}>{code}</option>)}
        <option value="unknown">{t("orchestration.retainedConflict")}</option>
      </select>
    </label>
    {result && <Outcome matched={success} message={success
      ? [result === "empty" && t("orchestration.retainedCopyNoSource"), t("orchestration.retainedCopyLimits")]
        .filter(Boolean).join(" ")
      : t(error)} />}
  </>;
}
