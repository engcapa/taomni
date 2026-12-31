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

type Evidence = {
  args: string;
  closed?: boolean;
  original?: { rolling: number };
  rotation?: { previous: string[]; rolling: string[]; oldSuffix: boolean };
  publication?: { moved: number; published: number };
};

export function BackupStagedCopyChoice(props: Evidence) {
  const t = useT();
  const [result, setResult] = useState("");
  const { rotation, publication, closed } = props;
  const guidance = props.original ? {
    ...help,
    blocked: "orchestration.originalCopyDenied",
    applied: "orchestration.originalCopyApplied",
    verified: "orchestration.originalCopyVerified",
  } as const : rotation ? {
    ...help,
    blocked: "orchestration.rotatingDenied",
    applied: "orchestration.rotatingApplied",
    verified: "orchestration.rotatingVerified",
  } as const : publication ? {
    ...help,
    blocked: "orchestration.publicationCopiesDenied",
    applied: "orchestration.publicationCopiesApplied",
    verified: "orchestration.publicationCopiesVerified",
  } as const : closed ? {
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
          <option value="blocked">{t(props.original ? "orchestration.originalCopyBlocked"
            : rotation ? "orchestration.rotatingBlocked"
            : publication ? "orchestration.publicationCopiesBlocked"
            : closed ? "orchestration.closedCopyBlocked" : "orchestration.stagedCopyBlocked")}</option>
          <option value="changed">{t("orchestration.journalChanged")}</option>
          <option value="incomplete">{t("orchestration.journalIncomplete")}</option>
          <option value="applied">{t("orchestration.journalApplied")}</option>
          <option value="verified">{t("orchestration.stagedCopyVerified")}</option>
        </select>
      </label>
      {result === "eligible" && <SelectFamily {...props} />}
      {Object.hasOwn(help, result) && <p role="status" data-testid="backup-copy-next">
        {t(guidance[result as keyof typeof help])}
      </p>}
    </>
  );
}

function SelectFamily(props: Evidence) {
  const t = useT();
  const [value, setValue] = useState("");
  const havePrevious = !props.original && (props.rotation ? props.rotation.previous.length > 0
    : props.publication?.moved !== 0);
  const haveRolling = props.rotation?.rolling.length !== 0;
  const family = families.find((name) => name === value && (name === "previous" ? havePrevious : haveRolling));
  return (
    <>
      <p>{t("orchestration.stagedCopyChoose")}</p>
      <label className="block">{t("orchestration.stagedCopyFamily")}
        <select className="taomni-input w-full" data-testid="backup-copy-family" value={value}
          onChange={(event) => setValue(event.target.value)}>
          <option value="">{t("orchestration.rotationSelect")}</option>
          {havePrevious && <option value="previous">{t("orchestration.stagedCopyOld")}</option>}
          {haveRolling && <option value="rolling">{t(props.original ? "orchestration.originalCopyOld" : props.rotation?.oldSuffix
            ? "orchestration.rotatingOld" : "orchestration.stagedCopyNew")}</option>}
        </select>
      </label>
      {family && <SelectFile {...props} family={family} key={family} />}
    </>
  );
}

type Selection = Evidence & { family: Family };

function SelectFile(props: Selection) {
  const { family, publication } = props;
  const t = useT();
  const [value, setValue] = useState("");
  const count = family === "previous" ? publication?.moved : props.original?.rolling ?? publication?.published;
  const available = props.rotation?.[family] ?? (count === 1 ? names.slice(0, 1) : names);
  const selected = available.find((name) => name === value);
  return (
    <>
      <label className="block">{t("orchestration.stagedCopyName")}
        <select className="taomni-input w-full" data-testid="backup-copy-file" value={value}
          onChange={(event) => setValue(event.target.value)}>
          <option value="">{t("orchestration.rotationSelect")}</option>
          {available.map((name) => <option key={name} value={name}>{name}</option>)}
        </select>
      </label>
      {selected && <Confirm {...props} key={selected} name={selected} />}
    </>
  );
}

function Confirm({ args, closed, publication, rotation, original, family, name }: Selection & { name: string }) {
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
        {t(original ? "orchestration.originalCopyOne" : "orchestration.stagedCopyBoth", { family, name })}
      </label>
      <label className="flex min-h-6 items-start gap-2">
        <input className="taomni-checkbox" type="checkbox" data-testid="backup-copy-members" checked={members}
          disabled={!both} onChange={(event) => { setMembers(event.target.checked); setJournal(false); setHistory(false); }} />
        {t(original || rotation || publication ? "orchestration.publicationCopiesMembers"
          : closed ? "orchestration.closedCopyMembers" : "orchestration.stagedCopyMembers")}
      </label>
      <label className="flex min-h-6 items-start gap-2">
        <input className="taomni-checkbox" type="checkbox" data-testid="backup-copy-journal" checked={journal}
          disabled={!members} onChange={(event) => { setJournal(event.target.checked); setHistory(false); }} />
        {t(original ? "orchestration.originalCopyJournal" : rotation ? "orchestration.rotatingJournal"
          : publication ? "orchestration.publicationCopiesJournal"
          : closed ? "orchestration.closedCopyJournal" : "orchestration.stageGroupJournal")}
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
            + (original ? "--agent-protect-original-copy" + args
              : rotation ? "--agent-protect-rotating-copy" + args
              : publication ? "--agent-protect-published-copy" + args
              : closed ? "--protect-closed-copy" + args + " --verified-cleanup-complete" : "--protect-staged-copy" + args)
            + " --family " + family
            + " --agent-file " + name + " --bytes <bytes> "
            + (original ? "--verified-unrotated-family" : "--verified-both-families")
            + " --verified-all-members"
            + ' --verified-original-journal --verified-read-only-history --profile-dir "<data-directory>"'
            + " --confirm-review <review> --json"}
        </code>
      </div>}
    </>
  );
}
