// Show an offline template only. The owner never pastes paths, hashes,
// byte counts, object IDs or approval tokens in this window.
import { useState } from "react";
import { useT } from "../../../lib/i18n";
import { BackupStagedCopyChoice } from "./BackupStagedCopyChoice";

const layouts = [
  { id: "one", count: 1, cleared: 0, label: "orchestration.stageOrdinalOne" },
  { id: "two", count: 2, cleared: 0, label: "orchestration.stageGroupTwo" },
  { id: "three", count: 3, cleared: 0, label: "orchestration.stageGroupThree" },
  { id: "twoOne", count: 2, cleared: 1, label: "orchestration.stageTailTwoOne" },
  { id: "threeOne", count: 3, cleared: 1, label: "orchestration.stageTailThreeOne" },
  { id: "threeTwo", count: 3, cleared: 2, label: "orchestration.stageTailThreeTwo" },
] as const;
type Layout = typeof layouts[number];
type Member = { ordinal: number; name: string };

const executable = "taomni-cli orchestration profile-privacy ";
const directory = ' --profile-dir "<data-directory>"';
const help = {
  blocked: "orchestration.stageOrdinalBlockedHelp",
  changed: "orchestration.stageGroupChangedHelp",
  incomplete: "orchestration.remainderInterruptedHelp",
  applied: "orchestration.stageOrdinalAppliedHelp",
  verified: "orchestration.stageOrdinalNext",
} as const;

export function BackupStagedOrdinalGuide({ copies = false }: { copies?: boolean }) {
  const t = useT();
  const [choice, setChoice] = useState("");
  const layout = layouts.find((item) => item.id === choice);
  return (
    <div className="space-y-2 break-words" data-testid="backup-ordinal-guide">
      <p className="text-ui-warning" data-testid="backup-ordinal-stop">{t("orchestration.stageOrdinalStop")}</p>
      <label className="block">{t("orchestration.stageGroupLayout")}
        <select className="taomni-input w-full" data-testid="backup-ordinal-layout" value={choice}
          onChange={(event) => setChoice(event.target.value)}>
          <option value="">{t("orchestration.rotationSelect")}</option>
          {layouts.map((item) => <option key={item.id} value={item.id}>{t(item.label)}</option>)}
        </select>
      </label>
      {layout && <Evidence key={layout.id} layout={layout} copies={copies} />}
    </div>
  );
}

function Evidence({ layout, copies }: { layout: Layout; copies: boolean }) {
  const t = useT();
  const [source, setSource] = useState("");
  const { count, cleared } = layout;
  const partial = cleared > 0;
  const names = ["notes.db", "orchestration.db", "taomni.db"].filter((_, i) =>
    i === 1 || (i === 0 && count === 3 && !partial) || (i === 2 && count - cleared >= 2));
  const args = " <id> --staged-files " + count + " --cleared " + cleared
    + " --commit-sha256 <commit> --stage-sha256 <stage>" + (partial ? " --tail-sha256 <tail>" : "")
    + " --verified-independent-record";
  return (
    <>
      <p className="select-text break-words" data-testid="backup-ordinal-records">
        {partial ? t("orchestration.stageTailFiles", { cleared }) : t("orchestration.remainderEvidence")}
      </p>
      {partial && <p>{t("orchestration.stageTailEvidence")}</p>}
      <label className="block">{t("orchestration.remainderSource")}
        <select className="taomni-input w-full" data-testid="backup-ordinal-source" value={source}
          onChange={(event) => setSource(event.target.value)}>
          <option value="">{t("orchestration.closedChoose")}</option>
          <option value="originals">{t(partial ? "orchestration.stageTailOriginals" : "orchestration.remainderPair")}</option>
          <option value="unknown">{t("orchestration.closedNoProof")}</option>
        </select>
      </label>
      {source === "unknown" && <p role="alert" className="text-ui-warning" data-testid="backup-ordinal-missing">
        {t(partial ? "orchestration.stageTailMissing" : "orchestration.remainderStop")}
      </p>}
      {source === "originals" && <>
        <code className="block select-text break-all" data-testid="backup-ordinal-command">
          {executable + (copies ? "--staged-copies" : "--staged-ordinals") + args + directory + " --json"}
        </code>
        <p data-testid="backup-ordinal-check">{t(copies ? "orchestration.stagedCopyCheck" : "orchestration.stageOrdinalCheck", {
          count, cleared, partial: String(partial), names: names.join(", "),
        })}</p>
        {copies ? <BackupStagedCopyChoice args={args} /> : <Result args={args} layout={layout} />}
      </>}
    </>
  );
}

function Result({ args, layout }: { args: string; layout: Layout }) {
  const t = useT();
  const [value, setValue] = useState("");
  return (
    <>
      <label className="block">{t("orchestration.journalLabel")}
        <select className="taomni-input w-full" data-testid="backup-ordinal-result" value={value}
          onChange={(event) => setValue(event.target.value)}>
          <option value="">{t("orchestration.journalChoose")}</option>
          <option value="eligible">{t("orchestration.stageOrdinalEligible")}</option>
          <option value="blocked">{t("orchestration.stageOrdinalBlocked")}</option>
          <option value="changed">{t("orchestration.journalChanged")}</option>
          <option value="incomplete">{t("orchestration.journalIncomplete")}</option>
          <option value="applied">{t("orchestration.journalApplied")}</option>
          <option value="verified">{t("orchestration.journalVerified")}</option>
        </select>
      </label>
      {value === "eligible" && <SelectMember layout={layout} args={args} />}
      {Object.hasOwn(help, value) && <p role="status" data-testid="backup-ordinal-next">
        {t(help[value as keyof typeof help])}
      </p>}
    </>
  );
}

function SelectMember({ layout, args }: { layout: Layout; args: string }) {
  const t = useT();
  const [value, setValue] = useState("");
  // The journal sorts all four destinations, including absent sidecars.
  // The staging cleanup order never changes their original ordinals.
  const offset = layout.count === 3 ? 4 : 0;
  const rows = ["", "-journal", "-shm", "-wal"].map((suffix, index) =>
    ({ ordinal: index + offset, name: "orchestration.db" + suffix }));
  const selected = rows.find((item) => String(item.ordinal) === value);
  return (
    <>
      <p>{t("orchestration.stageOrdinalOptions")}</p>
      <label className="block">{t("orchestration.stageOrdinalPick")}
        <select className="taomni-input w-full" data-testid="backup-ordinal-member" value={value}
          onChange={(event) => setValue(event.target.value)}>
          <option value="">{t("orchestration.rotationSelect")}</option>
          {rows.map((row) => <option key={row.name} value={row.ordinal}>{row.ordinal} · {row.name}</option>)}
        </select>
      </label>
      {selected && <Confirm key={selected.ordinal} row={selected} args={args} />}
    </>
  );
}

function Confirm({ row, args }: { row: Member; args: string }) {
  const t = useT();
  const [members, setMembers] = useState(false);
  const [journal, setJournal] = useState(false);
  const [history, setHistory] = useState(false);
  return (
    <>
      <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="backup-ordinal-members" checked={members}
          onChange={(event) => { setMembers(event.target.checked); setJournal(false); setHistory(false); }} />
        {t("orchestration.stageOrdinalMembers", row)}
      </label>
      <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="backup-ordinal-journal" checked={journal}
          disabled={!members} onChange={(event) => { setJournal(event.target.checked); setHistory(false); }} />
        {t("orchestration.stageGroupJournal")}
      </label>
      <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="backup-ordinal-history" checked={history}
          disabled={!journal} onChange={(event) => setHistory(event.target.checked)} />
        {t("orchestration.stageOrdinalHistory")}
      </label>
      {members && journal && history && <div className="space-y-2" role="status" data-testid="backup-ordinal-apply">
        <p>{t("orchestration.stageOrdinalApply")}</p>
        <code className="block select-text break-all">
          {executable + "--protect-staged-ordinal" + args + " --ordinal " + row.ordinal + " --agent-file " + row.name
            + " --bytes <bytes> --verified-all-members --verified-original-journal --verified-read-only-history"
            + directory + " --confirm-review <review> --json"}
        </code>
      </div>}
    </>
  );
}
