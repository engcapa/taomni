// Each member was already checked against the original record. The only
// inputs to this guide are fixed choices. No bytes or paths are collected.
import { useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../../lib/i18n";
import { retainedAgentRoles } from "./retainedAgentRoles";

export type MissingCopy = {
  role: typeof retainedAgentRoles[number][0];
  ordinal: number;
  name: string;
};

function choice(control: HTMLSelectElement) {
  return control.selectedIndex < 0 ? "unknown" : control.value;
}

function Outcome({ text, success = false, focus = false }: { text: string; success?: boolean; focus?: boolean }) {
  const notice = useRef<HTMLParagraphElement>(null);
  useLayoutEffect(() => { if (focus) notice.current?.focus(); }, [focus]);
  return <p className="text-ui-warning" ref={notice} tabIndex={-1} role={success ? "status" : "alert"}
    data-testid="backup-retained-set-outcome">{text}</p>;
}

export function BackupRetainedCopySet({ rows }: { rows: MissingCopy[] }) {
  const t = useT();
  const [evidence, setEvidence] = useState("");
  return <section className="space-y-2 border-t border-[var(--taomni-card-border)] pt-2">
    <h4 className="font-medium">{t("orchestration.copySetTitle")}</h4>
    <p>{t("orchestration.copySetScope")}</p>
    <label className="block">{t("orchestration.copySetEvidence", { count: rows.length })}
      <select className="taomni-input w-full" data-testid="backup-retained-set-evidence" value={evidence}
        onChange={(event) => setEvidence(choice(event.currentTarget))}>
        <option value="">{t("orchestration.copySetSkip")}</option>
        <option value="independent">{t("orchestration.copySetIndependent")}</option>
        <option value="partial">{t("orchestration.copySetPartial")}</option>
        <option value="derived">{t("orchestration.retainedCopyDerived")}</option>
        <option value="live">{t("orchestration.retainedCopyLive")}</option>
        <option value="unknown">{t("orchestration.retainedUnsure")}</option>
      </select>
    </label>
    {evidence === "independent" ? <Comparison rows={rows} />
      : evidence && <Outcome text={t("orchestration.copySetEvidenceStop")} />}
  </section>;
}

const failures = {
  invalid: ["INVALID_INPUT", "orchestration.retainedPrimaryInvalidStop"],
  windows: ["WINDOWS_REQUIRED", "orchestration.retainedPrimaryWindowsStop"],
  terminal: ["RETAINED_SET_STREAM_REQUIRED", "orchestration.retainedCopyStreamStop"],
  stream: ["RETAINED_SET_STREAM_INVALID", "orchestration.retainedCopyStreamStop"],
  evidence: ["RETAINED_SET_EVIDENCE_FAILED", "orchestration.retainedCopyRecordStop"],
  content: ["RETAINED_SET_CONTENT_FAILED", "orchestration.copySetContentStop"],
} as const;

function Comparison({ rows }: { rows: MissingCopy[] }) {
  const t = useT();
  const [result, setResult] = useState("");
  const members = rows.map(({ ordinal, name }) => ordinal + ":" + name).join(",");
  const error = Object.hasOwn(failures, result) ? failures[result as keyof typeof failures][1]
    : "orchestration.copySetConflict";
  return <>
    {!result && <>
      <p className="text-ui-warning">{t("orchestration.copySetOffline")}</p>
      <p>{t("orchestration.copySetHeader")}</p>
      <p>{t("orchestration.copySetBody")}</p>
      <code className="block select-text whitespace-pre-wrap break-all" data-testid="backup-retained-set-command">
        {`taomni-cli orchestration profile-privacy --agent-retained-copy-set --copy-set-stdin --commit-sha256 "<independent-commit-digest>" --original-generation "<independent-generation>" --restore-id "<original-id>" --members "${members}" --verified-independent-record --verified-member-records --verified-member-sizes --json`}
      </code>
    </>}
    <p className="break-words">{t("orchestration.copySetReply")}</p>
    <label className="block">{t("orchestration.copySetResult", { count: rows.length })}
      <select className="taomni-input w-full" data-testid="backup-retained-set-result" value={result}
        onChange={(event) => setResult(choice(event.currentTarget) || "unknown")}>
        <option value="" disabled>{t("orchestration.retainedChoose")}</option>
        <option value="matched">{t("orchestration.copySetReported")}</option>
        {Object.entries(failures).map(([value, [code]]) => <option key={value} value={value}>{code}</option>)}
        <option value="unknown">{t("orchestration.retainedConflict")}</option>
      </select>
    </label>
    {result === "matched" ? <CheckRows rows={rows} /> : result && <Outcome text={t(error)} />}
  </>;
}

function CheckRows({ rows }: { rows: MissingCopy[] }) {
  const t = useT();
  const [answers, setAnswers] = useState(() => rows.map(() => ""));
  const [conflict, setConflict] = useState(false);
  if (conflict) return <Outcome focus text={t("orchestration.copySetConflict")} />;
  return <>
    <p>{t("orchestration.copySetCompare")}</p>
    {rows.map(({ ordinal, name, role }, index) => (
      <label key={ordinal} className="block break-words">{t("orchestration.copySetRow", {
        index: index + 1, ordinal, name,
      })}
        <select className="taomni-input w-full" data-testid={`backup-retained-set-${role}`}
          value={answers[index]} onChange={(event) => {
            const value = choice(event.currentTarget);
            if (value !== "nonempty" && !(value === "empty" && role !== "primary")) {
              setAnswers([]);
              setConflict(true);
              return;
            }
            setAnswers((prior) => prior.map((entry, i) => i === index ? value : entry));
          }}>
          <option value="" disabled>{t("orchestration.retainedChoose")}</option>
          <option value="nonempty">{t("orchestration.copySetNonempty")}</option>
          {role !== "primary" && <option value="empty">{t("orchestration.copySetEmpty")}</option>}
          <option value="conflict">{t("orchestration.retainedConflict")}</option>
        </select>
      </label>
    ))}
    {answers.every(Boolean) && <Outcome success text={t("orchestration.copySetLimits")} />}
  </>;
}
