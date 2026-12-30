// Offline guidance only. Use closed choices so the renderer cannot
// receive the actual profile, restore ID, records, path or approval.
import { useState } from "react";
import { useT } from "../../../lib/i18n";

type Layout = { staged: 2; cleared: 1 } | { staged: 3; cleared: 1 | 2 };
type Member = "orchestration.db" | "taomni.db";
const layoutOf = (value: string): Layout | undefined => {
  if (value === "two-one") return { staged: 2, cleared: 1 };
  if (value === "three-one") return { staged: 3, cleared: 1 };
  if (value === "three-two") return { staged: 3, cleared: 2 };
  return undefined;
};
const range = (min: number, max: number) => Array.from({ length: max - min + 1 }, (_, i) =>
  <option key={i + min} value={i + min}>{i + min}</option>);
const advice = {
  blocked: "orchestration.stageTailBlockedHelp",
  changed: "orchestration.stageTailChangedHelp",
  incomplete: "orchestration.remainderInterruptedHelp",
  applied: "orchestration.stageTailAppliedHelp",
  verified: "orchestration.remainderVerifiedHelp",
} as const;
const start = "taomni-cli orchestration profile-privacy ";
const evidence = " --commit-sha256 <commit> --stage-sha256 <stage> --tail-sha256 <tail>"
  + ' --verified-independent-record --profile-dir "<data-directory>"';

export function BackupStagedTailGuide() {
  const t = useT();
  const [choice, setChoice] = useState("");
  const layout = layoutOf(choice);

  return (
    <div className="space-y-2 break-words" data-testid="backup-tail-guide">
      <p className="text-ui-warning" data-testid="backup-tail-restrictions">{t("orchestration.stageTailStop")}</p>
      <p>{t("orchestration.stageTailEvidence")}</p>
      <label className="block">{t("orchestration.stageTailLayout")}
        <select className="taomni-input w-full" value={choice} data-testid="backup-tail-layout"
          onChange={(event) => setChoice(event.target.value)}>
          <option value="">{t("orchestration.rotationSelect")}</option>
          <option value="two-one">{t("orchestration.stageTailTwoOne")}</option>
          <option value="three-one">{t("orchestration.stageTailThreeOne")}</option>
          <option value="three-two">{t("orchestration.stageTailThreeTwo")}</option>
        </select>
      </label>
      {layout && <ChooseTarget key={choice} layout={layout} />}
    </div>
  );
}

function ChooseTarget({ layout }: { layout: Layout }) {
  const t = useT();
  const [role, setRole] = useState("");
  const sessions = layout.staged === 3 && layout.cleared === 1;
  const member = role === "agent" ? "orchestration.db" : role === "sessions" && sessions ? "taomni.db" : undefined;

  return (
    <>
      <p data-testid="backup-tail-order" role="status">
        {t(layout.staged === 2 ? "orchestration.stageTailTwoOne"
          : sessions ? "orchestration.stageTailThreeOne" : "orchestration.stageTailThreeTwo")}
      </p>
      <label className="block">{t("orchestration.stageTailRole")}
        <select className="taomni-input w-full" value={role} data-testid="backup-tail-role"
          onChange={(event) => setRole(event.target.value)}>
          <option value="">{t("orchestration.rotationSelect")}</option>
          <option value="agent">{t("orchestration.stageTailAgent")}</option>
          {sessions && <option value="sessions">{t("orchestration.stageCompanionSessions")}</option>}
        </select>
      </label>
      {member && <IndependentRecords key={member} member={member} layout={layout} />}
    </>
  );
}

type Target = { layout: Layout; member: Member };

function IndependentRecords({ layout, member }: Target) {
  const t = useT();
  const [source, setSource] = useState("");
  const selection = " " + member + " <id> --staged-files " + layout.staged + " --cleared " + layout.cleared;
  return (
    <>
      <p data-testid="backup-tail-records" className="select-text break-all">
        {t("orchestration.stageTailFiles", { cleared: layout.cleared })}
      </p>
      <label className="block">{t("orchestration.stageTailSource")}
        <select className="taomni-input w-full" data-testid="backup-tail-source" value={source}
          onChange={(event) => setSource(event.target.value)}>
          <option value="">{t("orchestration.closedChoose")}</option>
          <option value="originals">{t("orchestration.stageTailOriginals")}</option>
          <option value="unknown">{t("orchestration.closedNoProof")}</option>
        </select>
      </label>
      {source === "unknown" && <p role="alert" className="text-ui-warning" data-testid="backup-tail-stop">
        {t("orchestration.stageTailMissing")}
      </p>}
      {source === "originals" && <>
        <code data-testid="backup-tail-command" className="block select-text break-all">
          {start + "--staged-tail" + selection + evidence + " --json"}
        </code>
        <p>{t("orchestration.stageTailChecks", {
          name: member, staged: layout.staged, cleared: layout.cleared, remaining: layout.staged - layout.cleared,
        })}</p>
        <Result member={member} layout={layout} selection={selection} />
      </>}
    </>
  );
}

function Result({ layout, member, selection }: Target & { selection: string }) {
  const t = useT();
  const [result, setResult] = useState("");
  return (
    <>
      <label className="block">{t("orchestration.journalLabel")}
        <select className="taomni-input w-full" value={result} data-testid="backup-tail-result"
          onChange={(event) => setResult(event.target.value)}>
          <option value="">{t("orchestration.journalChoose")}</option>
          <option value="eligible">{t("orchestration.stageCompanionEligible", { name: member })}</option>
          <option value="blocked">{t("orchestration.stageTailBlocked")}</option>
          <option value="changed">{t("orchestration.journalChanged")}</option>
          <option value="incomplete">{t("orchestration.journalIncomplete")}</option>
          <option value="applied">{t("orchestration.journalApplied")}</option>
          <option value="verified">{t("orchestration.remainderVerified")}</option>
        </select>
      </label>
      {result === "eligible" && <Counts layout={layout} member={member} selection={selection} />}
      {Object.hasOwn(advice, result) && <p role="status" data-testid="backup-tail-next">
        {t(advice[result as keyof typeof advice])}
      </p>}
    </>
  );
}

function Counts({ layout, member, selection }: Target & { selection: string }) {
  const t = useT();
  const [numbered, setNumbered] = useState("");
  const [previous, setPrevious] = useState("");
  const [original, setOriginal] = useState(false);
  const [history, setHistory] = useState(false);
  const complete = /^([1-9]|1[0-2])$/.test(numbered) && /^[0-4]$/.test(previous);
  const compatible = complete && Number(numbered) >= layout.staged && Number(numbered) <= 4 * layout.staged;

  function reset() {
    setOriginal(false);
    setHistory(false);
  }

  return (
    <>
      <label className="block">{t("orchestration.remainderNumbered")}
        <select className="taomni-input w-full" value={numbered} data-testid="backup-tail-numbered"
          onChange={(event) => { reset(); setNumbered(event.target.value); }}>
          <option value="">{t("orchestration.rotationSelect")}</option>
          {range(1, 12)}
        </select>
      </label>
      <label className="block">{t("orchestration.remainderPrevious")}
        <select className="taomni-input w-full" value={previous} data-testid="backup-tail-previous"
          onChange={(event) => { reset(); setPrevious(event.target.value); }}>
          <option value="">{t("orchestration.rotationSelect")}</option>
          {range(0, 4)}
        </select>
      </label>
      {complete && !compatible && <p data-testid="backup-tail-mismatch" role="alert" className="text-ui-warning">
        {t("orchestration.stageTailMismatch", { min: layout.staged, max: 4 * layout.staged })}
      </p>}
      {compatible && <>
        <label className="flex min-h-6 items-start gap-2">
          <input type="checkbox" className="taomni-checkbox" data-testid="backup-tail-original" checked={original}
            onChange={(event) => { setHistory(false); setOriginal(event.target.checked); }} />
          {t("orchestration.stageTailConfirm")}
        </label>
        <label className="flex min-h-6 items-start gap-2">
          <input type="checkbox" className="taomni-checkbox" data-testid="backup-tail-history" checked={history}
            disabled={!original} onChange={(event) => setHistory(event.target.checked)} />
          {t("orchestration.stageCompanionHistory", { name: member })}
        </label>
        {original && history && <div role="status" className="space-y-2" data-testid="backup-tail-next">
          <p>{t("orchestration.stageTailAdvice")}</p>
          <code className="block select-text break-all">
            {start + "--protect-staged-tail" + selection + " --bytes <bytes> --numbered-files " + numbered
              + " --previous-files " + previous + " --verified-original-journal --verified-read-only-history"
              + evidence + " --confirm-review <review> --json"}
          </code>
        </div>}
      </>}
    </>
  );
}
