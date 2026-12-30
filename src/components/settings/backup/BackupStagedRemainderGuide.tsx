// Offline instructions only. The UI never asks for the real path, file
// sizes, owner, original digests, restore ID or one-use review.
import { useState } from "react";
import { useT } from "../../../lib/i18n";

const outcomes = {
  blocked: "orchestration.remainderBlockedHelp",
  changed: "orchestration.remainderChangedHelp",
  incomplete: "orchestration.remainderInterruptedHelp",
  applied: "orchestration.remainderAppliedHelp",
  verified: "orchestration.remainderVerifiedHelp",
} as const;

const start = "taomni-cli orchestration profile-privacy ";
const proof = '--commit-sha256 <commit> --stage-sha256 <stage> --verified-independent-record --profile-dir "<data-directory>"';
const range = (min: number, max: number) => Array.from({ length: max - min + 1 }, (_, i) =>
  <option key={i + min} value={i + min}>{i + min}</option>);

type Companion = "taomni.db" | "notes.db";

export function BackupStagedCompanionGuide() {
  const t = useT();
  const [choice, setChoice] = useState("");
  const name = choice === "sessions" ? "taomni.db" : choice === "notes" ? "notes.db" : undefined;
  return (
    <div className="space-y-2 break-words" data-testid="backup-companion-guide">
      <label className="block">{t("orchestration.stageCompanionLabel")}
        <select className="taomni-input w-full" data-testid="backup-companion-role" value={choice}
          onChange={(event) => setChoice(event.target.value)}>
          <option value="">{t("orchestration.rotationSelect")}</option>
          <option value="sessions">{t("orchestration.stageCompanionSessions")}</option>
          <option value="notes">{t("orchestration.stageCompanionNotes")}</option>
        </select>
      </label>
      <p className="text-ui-warning" data-testid="backup-companion-guards">
        {t("orchestration.stageCompanionGuard")}
      </p>
      {name && <BackupStagedRemainderGuide key={name} companion={name} />}
    </div>
  );
}

export function BackupStagedRemainderGuide({ companion }: { companion?: Companion } = {}) {
  const t = useT();
  const [source, setSource] = useState("");
  const [result, setResult] = useState("");
  const [staged, setStaged] = useState("");
  const [numbered, setNumbered] = useState("");
  const [previous, setPrevious] = useState("");
  const [original, setOriginal] = useState(false);
  const [history, setHistory] = useState(false);
  const complete = /^[1-3]$/.test(staged) && /^([1-9]|1[0-2])$/.test(numbered) && /^[0-4]$/.test(previous);
  const minimum = companion === "notes.db" ? 3 : companion === "taomni.db" ? 2 : 1;
  const compatible = complete && Number(staged) >= minimum
    && Number(numbered) >= Number(staged) && Number(numbered) <= 4 * Number(staged);
  const preview = companion ? "--companion-staged-remainder " + companion : "--agent-staged-remainder";
  const protect = companion ? "--companion-protect-staged-remainder " + companion : "--agent-protect-staged-remainder";

  function revoke() {
    setOriginal(false);
    setHistory(false);
  }
  function reset(value: string) {
    revoke();
    setResult(value);
    setStaged("");
    setNumbered("");
    setPrevious("");
  }

  return (
    <div data-testid="backup-remainder-guide" className="space-y-2 break-words">
      <p>{t("orchestration.remainderEvidence")}</p>
      <label className="block">{t("orchestration.remainderSource")}
        <select className="taomni-input w-full" data-testid="backup-remainder-source" value={source}
          onChange={(event) => { reset(""); setSource(event.target.value); }}>
          <option value="">{t("orchestration.closedChoose")}</option>
          <option value="pair">{t("orchestration.remainderPair")}</option>
          <option value="unknown">{t("orchestration.closedNoProof")}</option>
        </select>
      </label>
      <p data-testid="backup-remainder-stop" className="text-ui-warning" role={source === "unknown" ? "alert" : undefined}>
        {t("orchestration.remainderStop")}
      </p>
      {source === "pair" && <>
        <code className="block select-text break-all" data-testid="backup-remainder-command">
          {start + preview + " " + proof + " --json"}
        </code>
        <p>{companion
          ? t("orchestration.stageCompanionChecks", { name: companion, minimum })
          : t("orchestration.remainderChecks")}</p>
        <label className="block">{t("orchestration.journalLabel")}
          <select className="taomni-input w-full" data-testid="backup-remainder-result" value={result}
            onChange={(event) => reset(event.target.value)}>
            <option value="">{t("orchestration.journalChoose")}</option>
            <option value="eligible">{companion
              ? t("orchestration.stageCompanionEligible", { name: companion })
              : t("orchestration.remainderEligible")}</option>
            <option value="blocked">{t(companion
              ? "orchestration.stageCompanionBlocked" : "orchestration.remainderBlocked")}</option>
            <option value="changed">{t("orchestration.journalChanged")}</option>
            <option value="incomplete">{t("orchestration.journalIncomplete")}</option>
            <option value="applied">{t("orchestration.journalApplied")}</option>
            <option value="verified">{t("orchestration.remainderVerified")}</option>
          </select>
        </label>
        {result === "eligible" && <>
          <label className="block">{t("orchestration.remainderStaged")}
            <select data-testid="backup-remainder-staged" className="taomni-input w-full" value={staged}
              onChange={(event) => { revoke(); setStaged(event.target.value); }}>
              <option value="">{t("orchestration.rotationSelect")}</option>
              {range(1, 3)}
            </select>
          </label>
          <label className="block">{t("orchestration.remainderNumbered")}
            <select data-testid="backup-remainder-numbered" className="taomni-input w-full" value={numbered}
              onChange={(event) => { revoke(); setNumbered(event.target.value); }}>
              <option value="">{t("orchestration.rotationSelect")}</option>
              {range(1, 12)}
            </select>
          </label>
          <label className="block">{t("orchestration.remainderPrevious")}
            <select data-testid="backup-remainder-previous" className="taomni-input w-full" value={previous}
              onChange={(event) => { revoke(); setPrevious(event.target.value); }}>
              <option value="">{t("orchestration.rotationSelect")}</option>
              {range(0, 4)}
            </select>
          </label>
          {complete && !compatible && <p data-testid="backup-remainder-mismatch" role="alert" className="text-ui-warning">
            {t("orchestration.remainderMismatch")}
          </p>}
          {compatible && <>
            <label className="flex min-h-6 items-start gap-2">
              <input className="taomni-checkbox" type="checkbox" data-testid="backup-remainder-original" checked={original}
                onChange={(event) => { setHistory(false); setOriginal(event.target.checked); }} />
              {t("orchestration.remainderConfirm")}
            </label>
            <label className="flex min-h-6 items-start gap-2">
              <input className="taomni-checkbox" type="checkbox" data-testid="backup-remainder-history"
                disabled={!original} checked={history} onChange={(event) => setHistory(event.target.checked)} />
              {companion ? t("orchestration.stageCompanionHistory", { name: companion })
                : t("orchestration.remainderHistory")}
            </label>
            {original && history && <div role="status" data-testid="backup-remainder-next" className="space-y-2">
              <p>{t("orchestration.remainderAdvice")}</p>
              <code className="block select-text break-all">{start + protect + " <id> --bytes <bytes>"
                + " --staged-files " + staged + " --numbered-files " + numbered + " --previous-files " + previous
                + " --verified-original-journal --verified-read-only-history " + proof + " --confirm-review <review> --json"}</code>
            </div>}
          </>}
        </>}
        {Object.hasOwn(outcomes, result) && <p role="status" data-testid="backup-remainder-next">
          {t(outcomes[result as keyof typeof outcomes])}
        </p>}
      </>}
    </div>
  );
}
