// Manual comparisons of separately preserved records only. Keep every byte,
// free-form identifier and actual profile path outside this guide.
import { useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../../lib/i18n";

type Group = "0" | "4";
type Member = { ordinal: number; name: string };
// committed_layout::roles numbers sorted destinations *before* checking
// existence. The CLI uses this order for both groups, including all gaps.
const roles = [
  ["primary", "orchestration.db"],
  ["journal", "orchestration.db-journal"],
  ["shm", "orchestration.db-shm"],
  ["wal", "orchestration.db-wal"],
] as const;

function Stop({ message, focus }: { message: string; focus?: boolean }) {
  const notice = useRef<HTMLParagraphElement>(null);
  useLayoutEffect(() => { if (focus) notice.current?.focus(); }, [focus]);
  return <p role="alert" tabIndex={-1} ref={notice} className="text-ui-warning"
    data-testid="backup-retained-missing-stop">{message}</p>;
}

export function BackupRetainedMissing() {
  const t = useT();
  const [group, setGroup] = useState("");
  return <>
    <p className="text-ui-warning">{t("orchestration.missingRecordsScope")}</p>
    <label className="block">{t("orchestration.missingRecordsGroup")}
      <select className="taomni-input w-full" data-testid="backup-retained-missing-group"
        value={group} onChange={(event) => setGroup(event.currentTarget.value || "unknown")}>
        <option value="" disabled>{t("orchestration.retainedChoose")}</option>
        <option value="0">{t("orchestration.missingRecordsZero")}</option>
        <option value="4">{t("orchestration.missingRecordsFour")}</option>
        <option value="unknown">{t("orchestration.retainedUnsure")}</option>
      </select>
    </label>
    {group === "0" || group === "4" ? <Layout key={group} group={group} />
      : group && <Stop message={t("orchestration.missingRecordsLayoutStop")} />}
  </>;
}

function Layout({ group }: { group: Group }) {
  const t = useT();
  const [members, setMembers] = useState("");
  const [others, setOthers] = useState("");
  const badCount = !!members && !/^[2-4]$/.test(members);
  const badOthers = !!others && !(group === "4" ? /^[2-8]$/ : /^[0-4]$/).test(others);
  return <>
    <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
      <label className="min-w-0 break-words">{t("orchestration.missingRecordsMembers")}
        <select className="taomni-input w-full" data-testid="backup-retained-missing-members"
          value={members} onChange={(event) => setMembers(event.currentTarget.value || "unknown")}>
          <option value="" disabled>{t("orchestration.retainedChoose")}</option>
          {[1, 2, 3, 4].map((n) => <option key={n} value={n}>{n}</option>)}
          <option value="unknown">{t("orchestration.retainedUnsure")}</option>
        </select>
      </label>
      <label className="min-w-0 break-words">{t("orchestration.missingRecordsOthers")}
        <select className="taomni-input w-full" data-testid="backup-retained-missing-others"
          value={others} onChange={(event) => setOthers(event.currentTarget.value || "unknown")}>
          <option value="" disabled>{t("orchestration.retainedChoose")}</option>
          {Array.from({ length: 9 }, (_, n) => <option key={n} value={n}>{n}</option>)}
          <option value="unknown">{t("orchestration.retainedUnsure")}</option>
        </select>
      </label>
    </div>
    {badCount || badOthers ? <Stop message={t("orchestration.missingRecordsLayoutStop")} />
      : members && others && <Inventory key={members + "/" + others} group={group} total={Number(members)} />}
  </>;
}

function Inventory({ group, total }: { group: Group; total: number }) {
  const t = useT();
  const [slots, setSlots] = useState(() => roles.map(() => ""));
  const positions = roles.map(([role, name], i) => ({ role, name, ordinal: Number(group) + i }));
  const invalid = slots.some((value, i) => value && value !== "missing" && value !== "present" &&
    !(i !== 0 && value === "gap"));
  const omitted = positions.filter((_, i) => slots[i] === "missing");
  const declared = slots.filter((value) => value !== "gap").length;
  return <>
    <p>{t("orchestration.missingRecordsInventory")}</p>
    {positions.map(({ ordinal, name, role }, i) => (
      <label className="block break-all" key={role}>{ordinal} · {name}
        <select className="taomni-input w-full" data-testid={`backup-retained-missing-${role}`}
          value={slots[i]} onChange={(event) => {
            const choice = event.currentTarget.value || "unknown";
            setSlots((prior) => prior.map((value, j) => j === i ? choice : value));
          }}>
          <option value="" disabled>{t("orchestration.retainedChoose")}</option>
          <option value="missing">{t("orchestration.missingRecordsIndependent")}</option>
          <option value="present">{t("orchestration.missingRecordsPresent")}</option>
          {i !== 0 && <option value="gap">{t("orchestration.missingRecordsGap")}</option>}
          <option value="altered">{t("orchestration.missingRecordsAltered")}</option>
          <option value="unknown">{t("orchestration.missingRecordsUnknown")}</option>
        </select>
      </label>
    ))}
    {invalid ? <Stop message={t("orchestration.missingRecordsEvidenceStop")} />
      : slots.every(Boolean) && (declared !== total ? <Stop message={t("orchestration.missingRecordsLayoutStop")} />
        : omitted.length < 2 ? <Stop message={t("orchestration.missingRecordsSingleStop")} />
        : <Comparisons key={slots.join("/")} rows={omitted} />)}
  </>;
}

function Comparisons({ rows }: { rows: Member[] }) {
  const t = useT();
  const [position, pick] = useState("");
  const [checked, setChecked] = useState<number[]>([]);
  const [conflict, setConflict] = useState(false);
  const selected = rows.find((row) => String(row.ordinal) === position);
  const verified = selected && checked.includes(selected.ordinal);
  if (conflict || (position && !selected)) return <Stop focus message={t("orchestration.missingRecordsFailure")} />;
  return <>
    <p role="status" data-testid="backup-retained-missing-progress">
      {t("orchestration.missingRecordsProgress", { count: checked.length, total: rows.length })}
    </p>
    <label className="block">{t("orchestration.missingRecordsPick")}
      <select className="taomni-input w-full" data-testid="backup-retained-missing-position"
        value={position} onChange={(event) => pick(event.currentTarget.value || "unknown")}>
        <option value="" disabled>{t("orchestration.retainedChoose")}</option>
        {rows.map(({ ordinal, name }) => <option key={ordinal} value={ordinal}>
          {ordinal} · {name}{checked.includes(ordinal) && t("orchestration.missingRecordsChecked")}
        </option>)}
      </select>
    </label>
    {selected && <>
      {!verified && <>
        <p>{t("orchestration.retainedMemberPosition")}</p>
        <p>{t("orchestration.retainedMemberInput")}</p>
        <p>{t("orchestration.retainedMemberPrivacy")}</p>
        <code className="block select-text whitespace-pre-wrap break-all" data-testid="backup-retained-missing-command">
          {`taomni-cli orchestration profile-privacy --agent-retained-member-record --member-digest-and-journal-stdin --commit-sha256 "<independent-commit-digest>" --original-generation "<independent-generation>" --restore-id "<original-id>" --ordinal ${selected.ordinal} --agent-file "${selected.name}" --verified-independent-record --verified-member-record --json`}
        </code>
      </>}
      <p className="break-words">{t("orchestration.retainedMemberReply")}</p>
      <label className="block break-words">{t("orchestration.missingRecordsReply", {
        ordinal: selected.ordinal, name: selected.name,
      })}
        <select className="taomni-input w-full" data-testid="backup-retained-missing-result"
          value={verified ? "matched" : ""} onChange={(event) => {
            if (event.currentTarget.value !== "matched") {
              setConflict(true);
              setChecked([]);
            } else if (!verified) {
              setChecked((prior) => prior.includes(selected.ordinal) ? prior : [...prior, selected.ordinal]);
            }
          }}>
          <option value="" disabled>{t("orchestration.retainedChoose")}</option>
          <option value="matched">{t("orchestration.retainedMemberAgrees")}</option>
          <option value="selection">{t("orchestration.retainedMemberSelectionCode")}</option>
          <option value="digest">{t("orchestration.retainedMemberDigestCode")}</option>
          <option value="unknown">{t("orchestration.retainedConflict")}</option>
        </select>
      </label>
    </>}
    {checked.length === rows.length && <p role="status" className="text-ui-warning"
      data-testid="backup-retained-missing-complete">{t("orchestration.missingRecordsComplete")}</p>}
  </>;
}
