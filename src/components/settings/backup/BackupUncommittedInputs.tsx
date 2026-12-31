// Guidance is scoped to the main Windows settings window. No paths,
// approval tokens or real file sizes are collected in the renderer.
import { useState, type ChangeEvent } from "react";
import { useT } from "../../../lib/i18n";

const phases = ["unchanged", "replacing"] as const;
type Phase = typeof phases[number];
const sources = ["active", "staged"] as const;
type Source = typeof sources[number];
const names = ["", "-wal", "-shm", "-journal"].map((suffix) => "orchestration.db" + suffix);
const prefix = "taomni-cli orchestration profile-privacy ";
const directory = ' --profile-dir "<data-directory>"';
const guidance = {
  blocked: "orchestration.inputReviewDenied",
  changed: "orchestration.journalChangedHelp",
  incomplete: "orchestration.remainderInterruptedHelp",
  applied: "orchestration.inputReviewApplied",
  private: "orchestration.inputReviewNext",
} as const;

const emptyGuidance = {
  ...guidance,
  blocked: "orchestration.inputEmptyDenied",
  private: "orchestration.inputEmptyNext",
  applied: "orchestration.inputEmptyApplied",
} as const;

type ReviewPhase = { phase: Phase; first: boolean };

export function BackupUncommittedInputs({ first = false }: { first?: boolean }) {
  const t = useT();
  const [value, setValue] = useState("");
  const phase = phases.find((item) => item === value);
  return (
    <div className="space-y-2 break-words" data-testid="backup-input-guide">
      <label className="block">{t("orchestration.originalCopyState")}
        <select className="taomni-input w-full" data-testid="backup-input-state"
          value={value} onChange={(event) => setValue(event.target.value)}>
          <option value="">{t("orchestration.journalChoose")}</option>
          <option value="unchanged">{t("orchestration.originalCopyUnchanged")}</option>
          <option value="replacing">{t("orchestration.originalCopyReplacing")}</option>
        </select>
      </label>
      {phase && <Preview key={phase} phase={phase} first={first} />}
    </div>
  );
}

function Preview({ phase, first }: ReviewPhase) {
  const t = useT();
  const [result, setResult] = useState("");
  const advice = first ? emptyGuidance : guidance;
  const inspect = first ? "--agent-first-inputs" : "--agent-uncommitted-inputs";
  return (
    <>
      <code className="block select-text break-all" data-testid="backup-input-preview">
        {prefix + inspect + " --input-state " + phase + directory + " --json"}
      </code>
      <p>{t(first ? "orchestration.inputEmptyProof" : "orchestration.inputReviewProof", { state: phase })}</p>
      {phase === "replacing" && <p>{t("orchestration.originalCopyPrefix")}</p>}
      <label className="block">{t("orchestration.journalLabel")}
        <select className="taomni-input w-full" data-testid="backup-input-result"
          value={result} onChange={(event) => setResult(event.target.value)}>
          <option value="">{t("orchestration.journalChoose")}</option>
          <option value="eligible">{t("orchestration.inputReviewEligible")}</option>
          <option value="blocked">{t("orchestration.inputReviewBlocked")}</option>
          <option value="changed">{t("orchestration.journalChanged")}</option>
          <option value="incomplete">{t("orchestration.journalIncomplete")}</option>
          <option value="applied">{t("orchestration.journalApplied")}</option>
          <option value="private">{t("orchestration.inputReviewPrivate")}</option>
        </select>
      </label>
      {result === "eligible" && <Counts phase={phase} first={first} />}
      {Object.hasOwn(advice, result) && <p role="status" data-testid="backup-input-next">
        {t(advice[result as keyof typeof advice])}
      </p>}
    </>
  );
}

function Counts({ phase, first }: ReviewPhase) {
  const t = useT();
  const [counts, setCounts] = useState<number[]>([]);
  const replacing = phase === "replacing";
  const protect = first ? "--agent-protect-first-input" : "--agent-protect-uncommitted-input";
  const [active = 0, staged = 0, rolling] = counts;
  const replaced = replacing ? counts[3] ?? 0 : 0;
  const removed = replacing ? counts[4] ?? 0 : 0;
  const last = replacing ? 5 : 3;
  const numbered = counts[last];
  // Every non-Agent staged family needs its own numbered primary
  // and may have up to three sidecars. A missing slot is not a removal.
  const saved = active + removed;
  const low = saved + staged - 1;
  const high = Math.min(4 * staged, saved + 4 * (staged - 1));

  function field(index: number, min: number, max: number) {
    const enabled = index <= counts.length;
    const choices = Array.from({ length: enabled ? Math.max(0, max - min + 1) : 0 }, (_, n) => n + min);
    return {
      className: "taomni-input w-full",
      value: counts[index] ?? "",
      disabled: !enabled,
      onChange: (event: ChangeEvent<HTMLSelectElement>) => {
        const next = counts.slice(0, index);
        const choice = choices.find((value) => String(value) === event.target.value);
        if (next.length === index && choice !== undefined) next.push(choice);
        setCounts(next);
      },
      children: <>
        <option value="">{t("orchestration.rotationSelect")}</option>
        {choices.map((value) => <option key={value} value={value}>{value}</option>)}
      </>,
    };
  }

  return (
    <>
      <p>{t("orchestration.inputReviewCounts")}</p>
      <label className="block">{t("orchestration.inputReviewActive")}
        <select data-testid="backup-input-active" {...field(0, 1, 4)} />
      </label>
      <label className="block">{t("orchestration.inputReviewStaged")}
        <select data-testid="backup-input-staged" {...field(1, 1, 3)} />
      </label>
      <label className="block">{t(first ? "orchestration.inputEmptyCount" : "orchestration.originalCopyRolling")}
        <select data-testid="backup-input-rolling" {...(first ? field(2, 0, 0) : field(2, 1, 4))} />
      </label>
      {replacing && <>
        <label className="block">{t("orchestration.originalCopyReplaced")}
          <select data-testid="backup-input-replaced" {...field(3, 1, staged)} />
        </label>
        <label className="block">{t("orchestration.originalCopyRemoved")}
          <select data-testid="backup-input-removed" {...field(4, 0, Math.min(3 * replaced, 3 * staged + 1 - active))} />
        </label>
      </>}
      <label className="block">{t("orchestration.originalCopyNumbered")}
        <select data-testid="backup-input-numbered" {...field(last, low, high)} />
      </label>
      {counts.length === last + 1 && <Location key={counts.join("-")} active={active} first={first}
        command={prefix + protect + " --input-state " + phase + " <id>"
          + " --active-agent-files " + active + " --staged-files " + staged
          + " --rolling-files " + rolling + " --numbered-files " + numbered
          + " --replaced-primaries " + replaced + " --removed-sidecars " + removed
          + " --verified-original-intent" + (first ? " --verified-no-prior-agent-copy" : "")} />}
    </>
  );
}

function Location({ active, command, first }: { active: number; command: string; first: boolean }) {
  const t = useT();
  const [value, setValue] = useState("");
  const source = sources.find((item) => item === value);
  return (
    <>
      <label className="block">{t("orchestration.inputReviewLocation")}
        <select className="taomni-input w-full" data-testid="backup-input-source"
          value={value} onChange={(event) => setValue(event.target.value)}>
          <option value="">{t("orchestration.journalChoose")}</option>
          <option value="active">{t("orchestration.inputReviewLive")}</option>
          <option value="staged">{t("orchestration.inputReviewStage")}</option>
        </select>
      </label>
      {source && <FileChoice key={source} source={source} active={active} command={command} first={first} />}
    </>
  );
}

type Choice = { source: Source; command: string; first: boolean };

function FileChoice({ source, active, command, first }: Choice & { active: number }) {
  const t = useT();
  const [value, setValue] = useState("");
  const options = source === "staged" || active === 1 ? names.slice(0, 1) : names;
  const name = options.find((item) => item === value);
  return (
    <>
      <label className="block">{t("orchestration.inputReviewName")}
        <select className="taomni-input w-full" data-testid="backup-input-file"
          value={value} onChange={(event) => setValue(event.target.value)}>
          <option value="">{t("orchestration.journalChoose")}</option>
          {options.map((item) => <option key={item} value={item}>{item}</option>)}
        </select>
      </label>
      {name && <Confirm key={name} name={name} source={source} command={command} first={first} />}
    </>
  );
}

function Confirm({ source, name, command, first }: Choice & { name: string }) {
  const t = useT();
  const [accepted, setAccepted] = useState(0);

  function step(index: number) {
    return {
      className: "taomni-checkbox",
      checked: accepted > index,
      disabled: accepted < index,
      onChange: (event: ChangeEvent<HTMLInputElement>) => {
        if (accepted >= index) setAccepted(event.target.checked ? index + 1 : index);
      },
    };
  }

  return (
    <>
      <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" data-testid="backup-input-one" {...step(0)} />
        {t("orchestration.inputReviewOne", { source, name })}
      </label>
      <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" data-testid="backup-input-roles" {...step(1)} />
        {t("orchestration.inputReviewRoles")}
      </label>
      <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" data-testid="backup-input-journal" {...step(2)} />
        {t("orchestration.inputReviewJournal")}
      </label>
      {first && <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" data-testid="backup-input-empty" {...step(3)} />
        {t("orchestration.inputEmptyConsent")}
      </label>}
      <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" data-testid="backup-input-history" {...step(first ? 4 : 3)} />
        {t("orchestration.inputReviewHistory")}
      </label>
      {accepted === (first ? 5 : 4) && <div className="space-y-2" role="status" data-testid="backup-input-apply">
        <p>{t("orchestration.inputReviewCommand")}</p>
        <code className="block select-text break-all">
          {command + " --source " + source + " --agent-file " + name + " --bytes <bytes>"
            + " --verified-uncommitted-inputs --verified-all-members --verified-original-journal"
            + " --verified-read-only-history" + directory + " --confirm-review <review> --json"}
        </code>
      </div>}
    </>
  );
}
