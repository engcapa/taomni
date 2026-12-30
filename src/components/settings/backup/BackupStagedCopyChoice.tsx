// This guide provides placeholders only. It cannot inspect local files
// or grant access. Each offline decision selects one fixed generation.
import { useState } from "react";
import { useT } from "../../../lib/i18n";

const families = ["previous", "rolling"] as const;
const names = ["", "-journal", "-shm", "-wal"].map((suffix) => "orchestration.db" + suffix);
type Family = typeof families[number];
const help = {
  blocked: "orchestration.stageOrdinalBlockedHelp",
  changed: "orchestration.stageGroupChangedHelp",
  incomplete: "orchestration.remainderInterruptedHelp",
  applied: "orchestration.stagedCopyApplied",
  verified: "orchestration.stagedCopyNext",
} as const;

type Evidence = { args: string; closed?: boolean };

export function BackupStagedCopyChoice({ args, closed }: Evidence) {
  const t = useT();
  const [result, setResult] = useState("");
  const guidance = closed ? {
    ...help,
    blocked: "orchestration.closedCopyDenied",
    applied: "orchestration.closedCopyApplied",
    verified: "orchestration.closedCopyVerified",
  } as const : help;
  return (
    <>
      <label className="block">{t("orchestration.journalLabel")}
        <select className="taomni-input w-full" data-testid="backup-copy-result" value={result}
          onChange={(event) => setResult(event.target.value)}>
          <option value="">{t("orchestration.journalChoose")}</option>
          <option value="eligible">{t("orchestration.stagedCopyEligible")}</option>
          <option value="blocked">{t(closed ? "orchestration.closedCopyBlocked" : "orchestration.stagedCopyBlocked")}</option>
          <option value="changed">{t("orchestration.journalChanged")}</option>
          <option value="incomplete">{t("orchestration.journalIncomplete")}</option>
          <option value="applied">{t("orchestration.journalApplied")}</option>
          <option value="verified">{t("orchestration.stagedCopyVerified")}</option>
        </select>
      </label>
      {result === "eligible" && <SelectFamily closed={closed} args={args} />}
      {Object.hasOwn(help, result) && <p role="status" data-testid="backup-copy-next">
        {t(guidance[result as keyof typeof help])}
      </p>}
    </>
  );
}

function SelectFamily({ args, closed }: Evidence) {
  const t = useT();
  const [value, setValue] = useState("");
  const family = families.find((name) => name === value);
  return (
    <>
      <p>{t("orchestration.stagedCopyChoose")}</p>
      <label className="block">{t("orchestration.stagedCopyFamily")}
        <select className="taomni-input w-full" data-testid="backup-copy-family" value={value}
          onChange={(event) => setValue(event.target.value)}>
          <option value="">{t("orchestration.rotationSelect")}</option>
          <option value="previous">{t("orchestration.stagedCopyOld")}</option>
          <option value="rolling">{t("orchestration.stagedCopyNew")}</option>
        </select>
      </label>
      {family && <SelectFile closed={closed} args={args} family={family} key={family} />}
    </>
  );
}

type Selection = Evidence & { family: Family };

function SelectFile({ args, closed, family }: Selection) {
  const t = useT();
  const [value, setValue] = useState("");
  const selected = names.find((name) => name === value);
  return (
    <>
      <label className="block">{t("orchestration.stagedCopyName")}
        <select className="taomni-input w-full" data-testid="backup-copy-file" value={value}
          onChange={(event) => setValue(event.target.value)}>
          <option value="">{t("orchestration.rotationSelect")}</option>
          {names.map((name) => <option key={name} value={name}>{name}</option>)}
        </select>
      </label>
      {selected && <Confirm closed={closed} key={selected} family={family} name={selected} args={args} />}
    </>
  );
}

function Confirm({ args, closed, family, name }: Selection & { name: string }) {
  const t = useT();
  const [both, setBoth] = useState(false);
  const [members, setMembers] = useState(false);
  const [journal, setJournal] = useState(false);
  const [history, setHistory] = useState(false);
  return (
    <>
      <label className="flex min-h-6 items-start gap-2">
        <input className="taomni-checkbox" type="checkbox" data-testid="backup-copy-both" checked={both}
          onChange={(event) => {
            setBoth(event.target.checked);
            setMembers(false);
            setJournal(false);
            setHistory(false);
          }} />
        {t("orchestration.stagedCopyBoth", { family, name })}
      </label>
      <label className="flex min-h-6 items-start gap-2">
        <input className="taomni-checkbox" type="checkbox" data-testid="backup-copy-members" checked={members}
          disabled={!both} onChange={(event) => { setMembers(event.target.checked); setJournal(false); setHistory(false); }} />
        {t(closed ? "orchestration.closedCopyMembers" : "orchestration.stagedCopyMembers")}
      </label>
      <label className="flex min-h-6 items-start gap-2">
        <input className="taomni-checkbox" type="checkbox" data-testid="backup-copy-journal" checked={journal}
          disabled={!members} onChange={(event) => { setJournal(event.target.checked); setHistory(false); }} />
        {t(closed ? "orchestration.closedCopyJournal" : "orchestration.stageGroupJournal")}
      </label>
      <label className="flex min-h-6 items-start gap-2">
        <input className="taomni-checkbox" type="checkbox" data-testid="backup-copy-history" checked={history}
          disabled={!journal} onChange={(event) => setHistory(event.target.checked)} />
        {t("orchestration.stageOrdinalHistory")}
      </label>
      {both && members && journal && history && <div className="space-y-2" role="status" data-testid="backup-copy-apply">
        <p>{t("orchestration.stagedCopyApply")}</p>
        <code className="block select-text break-all">
          {"taomni-cli orchestration profile-privacy "
            + (closed ? "--protect-closed-copy" + args + " --verified-cleanup-complete" : "--protect-staged-copy" + args)
            + " --family " + family
            + " --agent-file " + name + " --bytes <bytes> --verified-both-families --verified-all-members"
            + ' --verified-original-journal --verified-read-only-history --profile-dir "<data-directory>"'
            + " --confirm-review <review> --json"}
        </code>
      </div>}
    </>
  );
}
