// The committed journal sorts all destinations before recording absences.
// Notes precede Agent, sessions follow it. The CLI preview is authoritative
// for the actual members and gaps. Never renumber the visible rows.
import { useState } from "react";
import { useT } from "../../../lib/i18n";

const members = [0, 4].flatMap((base) => ["", "-journal", "-shm", "-wal"].map((suffix, index) => ({
  ordinal: base + index,
  name: "orchestration.db" + suffix,
})));

export function BackupJournalMember() {
  const t = useT();
  const [value, setValue] = useState("");
  const selected = members.find((row) => String(row.ordinal) === value);
  return (
    <>
      <p>{t("orchestration.journalMemberProof")}</p>
      <p>{t("orchestration.journalCompare")}</p>
      <p>{t("orchestration.journalMemberLayout")}</p>
      <label className="block">{t("orchestration.journalMemberField")}
        <select className="taomni-input w-full" value={value} data-testid="backup-journal-member"
          onChange={(event) => setValue(event.currentTarget.value)}>
          <option value="">{t("orchestration.journalMemberChoose")}</option>
          {members.map(({ ordinal, name }) => (
            <option value={ordinal} key={ordinal}>{ordinal} · {name}</option>
          ))}
        </select>
      </label>
      {selected && <Confirm key={selected.ordinal} member={selected} />}
    </>
  );
}

function Confirm({ member }: { member: typeof members[number] }) {
  const t = useT();
  const [verified, setVerified] = useState(false);
  const [history, setHistory] = useState(false);
  return (
    <>
      <label className="flex min-h-6 items-start gap-2">
        <input className="taomni-checkbox" type="checkbox" data-testid="backup-journal-verified"
          checked={verified} onChange={(event) => {
            setVerified(event.currentTarget.checked);
            setHistory(false);
          }} />
        {t("orchestration.journalMemberMatch", member)}
      </label>
      <label className="flex min-h-6 items-start gap-2">
        <input className="taomni-checkbox" type="checkbox" data-testid="backup-journal-history"
          disabled={!verified} checked={history} onChange={(event) => setHistory(verified && event.currentTarget.checked)} />
        {t("orchestration.journalMemberHistory")}
      </label>
      {verified && history && <div role="status" className="space-y-2" data-testid="backup-journal-apply">
        <p>{t("orchestration.journalApprove", member)}</p>
        <code className="block select-text break-all">
          {'taomni-cli orchestration profile-privacy --agent-journal-member "<id>" --ordinal ' + member.ordinal
            + ' --verified-original-journal --verified-read-only-history --profile-dir "<data-directory>"'
            + ' --confirm-review "<review>" --json'}
        </code>
      </div>}
    </>
  );
}
