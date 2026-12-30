// Closed choices only. Paths, restoration IDs, byte counts and the
// independent records stay outside the renderer.
import { useState } from "react";
import { useT } from "../../../lib/i18n";

const roles = [
  { id: "notes", name: "notes.db", label: "orchestration.stageCompanionNotes" },
  { id: "agent", name: "orchestration.db", label: "orchestration.stageTailAgent" },
  { id: "sessions", name: "taomni.db", label: "orchestration.stageCompanionSessions" },
] as const;
type Member = typeof roles[number];
type Layout = { staged: 3; cleared: 1 } | { staged: 2 | 3; cleared: 0 };
function layoutOf(value: string): Layout | undefined {
  if (value === "two") return { staged: 2, cleared: 0 };
  if (value === "three") return { staged: 3, cleared: 0 };
  if (value === "partial") return { staged: 3, cleared: 1 };
}

const advice = {
  blocked: "orchestration.stageGroupBlockedHelp",
  changed: "orchestration.stageGroupChangedHelp",
  incomplete: "orchestration.remainderInterruptedHelp",
  applied: "orchestration.stageGroupAppliedHelp",
  verified: "orchestration.stageGroupVerifiedHelp",
} as const;

const start = "taomni-cli orchestration profile-privacy ";
type Selection = { layout: Layout; target: Member; members: readonly Member[] };

export function BackupStagedGroupGuide() {
  const t = useT();
  const [choice, setChoice] = useState("");
  const layout = layoutOf(choice);
  return (
    <div className="space-y-2 break-words" data-testid="backup-group-guide">
      <p className="text-ui-warning" data-testid="backup-group-stop">{t("orchestration.stageGroupStop")}</p>
      <label className="block">{t("orchestration.stageGroupLayout")}
        <select className="taomni-input w-full" data-testid="backup-group-layout" value={choice}
          onChange={(event) => setChoice(event.target.value)}>
          <option value="">{t("orchestration.rotationSelect")}</option>
          <option value="two">{t("orchestration.stageGroupTwo")}</option>
          <option value="three">{t("orchestration.stageGroupThree")}</option>
          <option value="partial">{t("orchestration.stageTailThreeOne")}</option>
        </select>
      </label>
      {layout && <Target key={choice} layout={layout} />}
    </div>
  );
}

function Target({ layout }: { layout: Layout }) {
  const t = useT();
  const [choice, setChoice] = useState("");
  const members = roles.slice(roles.length - layout.staged + layout.cleared);
  const target = members.find((member) => member.id === choice);
  return (
    <>
      <p className="select-text break-words" data-testid="backup-group-records">
        {layout.cleared ? t("orchestration.stageTailFiles", { cleared: 1 }) : t("orchestration.remainderEvidence")}
      </p>
      {layout.cleared === 1 && <p>{t("orchestration.stageTailEvidence")}</p>}
      <label className="block">{t("orchestration.stageTailRole")}
        <select className="taomni-input w-full" data-testid="backup-group-role" value={choice}
          onChange={(event) => setChoice(event.target.value)}>
          <option value="">{t("orchestration.rotationSelect")}</option>
          {members.map((member) => <option key={member.id} value={member.id}>{t(member.label)}</option>)}
        </select>
      </label>
      {target && <Evidence key={target.id} target={target} members={members} layout={layout} />}
    </>
  );
}

function Evidence(selection: Selection) {
  const { layout, members, target } = selection;
  const t = useT();
  const [source, setSource] = useState("");
  const partial = layout.cleared === 1;
  const args = " " + target.name + " <id> --staged-files " + layout.staged + " --cleared " + layout.cleared;
  const proof = " --commit-sha256 <commit> --stage-sha256 <stage>" + (partial ? " --tail-sha256 <tail>" : "")
    + ' --verified-independent-record --profile-dir "<data-directory>"';
  return (
    <>
      <label className="block">{t("orchestration.remainderSource")}
        <select className="taomni-input w-full" data-testid="backup-group-source" value={source}
          onChange={(event) => setSource(event.target.value)}>
          <option value="">{t("orchestration.closedChoose")}</option>
          <option value="originals">{t(partial ? "orchestration.stageTailOriginals" : "orchestration.remainderPair")}</option>
          <option value="unknown">{t("orchestration.closedNoProof")}</option>
        </select>
      </label>
      {source === "unknown" && <p role="alert" className="text-ui-warning" data-testid="backup-group-missing">
        {t(partial ? "orchestration.stageTailMissing" : "orchestration.remainderStop")}
      </p>}
      {source === "originals" && <>
        <code className="block select-text break-all" data-testid="backup-group-command">
          {start + "--staged-group" + args + proof + " --json"}
        </code>
        <p>{t("orchestration.stageGroupCheck", { name: target.name, staged: layout.staged, cleared: layout.cleared })}</p>
        <p data-testid="backup-group-order">{t("orchestration.stageGroupOrder", {
          names: members.map((m) => m.name).join(", "), complete: String(!partial), partial: String(partial),
        })}</p>
        <Result {...selection} args={args} proof={proof} />
      </>}
    </>
  );
}

type Review = Selection & { args: string; proof: string };

function Result(review: Review) {
  const t = useT();
  const [result, setResult] = useState("");
  return (
    <>
      <label className="block">{t("orchestration.journalLabel")}
        <select className="taomni-input w-full" data-testid="backup-group-result" value={result}
          onChange={(event) => setResult(event.target.value)}>
          <option value="">{t("orchestration.journalChoose")}</option>
          <option value="eligible">{t("orchestration.stageCompanionEligible", { name: review.target.name })}</option>
          <option value="blocked">{t("orchestration.stageGroupBlocked")}</option>
          <option value="changed">{t("orchestration.journalChanged")}</option>
          <option value="incomplete">{t("orchestration.journalIncomplete")}</option>
          <option value="applied">{t("orchestration.journalApplied")}</option>
          <option value="verified">{t("orchestration.remainderVerified")}</option>
        </select>
      </label>
      {result === "eligible" && <Match {...review} />}
      {Object.hasOwn(advice, result) && <p role="status" data-testid="backup-group-next">
        {t(advice[result as keyof typeof advice])}
      </p>}
    </>
  );
}

function sharedLists({ members, target }: Selection) {
  const lists: string[] = [];
  for (let mask = 1; mask < 1 << members.length; mask++) {
    const subset = members.filter((_, index) => (mask & (1 << index)) !== 0);
    if (subset.includes(target)) lists.push(subset.map((m) => m.name).join(","));
  }
  return lists;
}

const counts = (min: number, max: number) => Array.from({ length: max - min + 1 }, (_, i) =>
  <option key={i + min} value={i + min}>{i + min}</option>);

function Match(review: Review) {
  const t = useT();
  const [shared, setShared] = useState("");
  const [numbered, setNumbered] = useState("");
  const [previous, setPrevious] = useState("");
  const choices = sharedLists(review);
  const complete = choices.includes(shared) && /^([1-9]|1[0-2])$/.test(numbered) && /^[0-4]$/.test(previous);
  const min = review.layout.staged;
  const max = min * 4;
  const matches = Number(numbered) >= min && Number(numbered) <= max;
  return (
    <>
      <label className="block">{t("orchestration.stageGroupShared")}
        <select className="taomni-input w-full" data-testid="backup-group-shared" value={shared}
          onChange={(event) => setShared(event.target.value)}>
          <option value="">{t("orchestration.rotationSelect")}</option>
          {choices.map((list) => <option key={list} value={list}>{list}</option>)}
        </select>
      </label>
      <label className="block">{t("orchestration.remainderNumbered")}
        <select className="taomni-input w-full" data-testid="backup-group-numbered" value={numbered}
          onChange={(event) => setNumbered(event.target.value)}>
          <option value="">{t("orchestration.rotationSelect")}</option>
          {counts(1, 12)}
        </select>
      </label>
      <label className="block">{t("orchestration.remainderPrevious")}
        <select className="taomni-input w-full" data-testid="backup-group-previous" value={previous}
          onChange={(event) => setPrevious(event.target.value)}>
          <option value="">{t("orchestration.rotationSelect")}</option>
          {counts(0, 4)}
        </select>
      </label>
      {complete && !matches && <p className="text-ui-warning" data-testid="backup-group-mismatch" role="alert">
        {t("orchestration.stageTailMismatch", { min, max })}
      </p>}
      {complete && matches && <Confirm key={[shared, numbered, previous].join("/")}
        review={review} shared={shared} numbered={numbered} previous={previous} />}
    </>
  );
}

function Confirm({ review, shared, numbered, previous }: {
  review: Review; shared: string; numbered: string; previous: string;
}) {
  const t = useT();
  const [members, setMembers] = useState(false);
  const [journal, setJournal] = useState(false);
  const [history, setHistory] = useState(false);
  return (
    <>
      <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="backup-group-members" checked={members}
          onChange={(event) => { setMembers(event.target.checked); setJournal(false); setHistory(false); }} />
        {t("orchestration.stageGroupMembers", { name: review.target.name })}
      </label>
      <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="backup-group-journal" checked={journal}
          disabled={!members} onChange={(event) => { setJournal(event.target.checked); setHistory(false); }} />
        {t("orchestration.stageGroupJournal")}
      </label>
      <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="backup-group-history" checked={history}
          disabled={!journal} onChange={(event) => setHistory(event.target.checked)} />
        {t("orchestration.stageGroupHistory")}
      </label>
      {members && journal && history && <div className="space-y-2" role="status" data-testid="backup-group-apply">
        <p>{t("orchestration.stageGroupApply")}</p>
        <code className="block select-text break-all">
          {start + "--protect-staged-group" + review.args + " --sizes <sizes> --read-shared " + shared
            + " --numbered-files " + numbered + " --previous-files " + previous
            + " --verified-all-members --verified-original-journal --verified-read-only-history"
            + review.proof + " --confirm-review <review> --json"}
        </code>
      </div>}
    </>
  );
}
