// Offline instructions only. The window receives no profile, digest,
// witness file, privilege, restore command or persistent selection.
import { BackupClosedCopies } from "./BackupClosedCopies";
import { useState } from "react";
import { useT } from "../../../lib/i18n";

const outcomes = {
  blocked: "orchestration.closedBlockedHelp",
  changed: "orchestration.closedChangedHelp",
  incomplete: "orchestration.closedInterruptedHelp",
  applied: "orchestration.closedAppliedHelp",
  verified: "orchestration.closedVerifiedHelp",
} as const;

const range = (min: number, max: number) => Array.from({ length: max - min + 1 }, (_, n) =>
  <option key={n + min} value={n + min}>{n + min}</option>);
const start = "taomni-cli orchestration profile-privacy ";
const proof = '--commit-sha256 <trusted-digest> --verified-independent-record --profile-dir "<data-directory>"';

export function BackupClosedGuide() {
  const t = useT();
  const [source, setSource] = useState("");
  const [result, setResult] = useState("");
  const [ordinal, setOrdinal] = useState("");
  const [moved, setMoved] = useState("");
  const [published, setPublished] = useState("");
  const [guarded, setGuarded] = useState("");
  const [original, setOriginal] = useState(false);
  const [history, setHistory] = useState(false);
  const possible = source === "record" || source === "journal";
  const complete = /^[0-7]$/.test(ordinal) && /^[0-4]$/.test(moved)
    && /^[1-4]$/.test(published) && /^[0-8]$/.test(guarded);
  const compatible = complete && (Number(ordinal) >= 4 ? Number(guarded) >= 2 : Number(guarded) <= 4)
    && (Number(published) > 1 || Number(ordinal) % 4 === 0);

  function resetDecision() {
    setOriginal(false);
    setHistory(false);
  }
  function resetPreview(value: string) {
    resetDecision();
    setResult(value);
    setOrdinal("");
    setMoved("");
    setPublished("");
    setGuarded("");
  }

  return (
    <div className="space-y-2 break-words" data-testid="backup-closed-guide">
      <p>{t("orchestration.closedRecord")}</p>
      {source !== "unknown" && <p className="text-ui-warning">{t("orchestration.closedStop")}</p>}
      <label className="block">{t("orchestration.closedSource")}
        <select className="taomni-input w-full" data-testid="backup-closed-source" value={source}
          onChange={(event) => { resetPreview(""); setSource(event.target.value); }}>
          <option value="">{t("orchestration.closedChoose")}</option>
          <option value="families">{t("orchestration.closedCopySource")}</option>
          <option value="record">{t("orchestration.closedDigest")}</option>
          <option value="journal">{t("orchestration.closedJournal")}</option>
          <option value="unknown">{t("orchestration.closedNoProof")}</option>
        </select>
      </label>
      {source === "unknown" && <p className="text-ui-warning" role="alert" data-testid="backup-closed-stop">
        {t("orchestration.closedStop")}
      </p>}
      {source === "families" && <BackupClosedCopies />}
      {possible && <>
        {source === "journal" && <>
          <p>{t("orchestration.closedPowerShell")}</p>
          <code className="block select-text break-all" data-testid="backup-closed-journal">
            {"(Get-FileHash -Algorithm SHA256 -LiteralPath '<independent-copy>').Hash.ToLowerInvariant()"}
          </code>
        </>}
        <p>{t("orchestration.closedOrigin")}</p>
        <code className="block select-text break-all" data-testid="backup-closed-command">
          {start + "--agent-closed-members " + proof + " --json"}
        </code>
        <p>{t("orchestration.closedMatch")}</p>
        <label className="block">{t("orchestration.journalLabel")}
          <select data-testid="backup-closed-result" value={result} className="taomni-input w-full"
            onChange={(event) => resetPreview(event.target.value)}>
            <option value="">{t("orchestration.journalChoose")}</option>
            <option value="eligible">{t("orchestration.journalEligible")}</option>
            <option value="blocked">{t("orchestration.closedBlocked")}</option>
            <option value="changed">{t("orchestration.journalChanged")}</option>
            <option value="incomplete">{t("orchestration.journalIncomplete")}</option>
            <option value="applied">{t("orchestration.journalApplied")}</option>
            <option value="verified">{t("orchestration.journalVerified")}</option>
          </select>
        </label>
        {result === "eligible" && <>
          <label className="block">{t("orchestration.closedOrdinal")}
            <select data-testid="backup-closed-ordinal" value={ordinal} className="taomni-input w-full"
              onChange={(event) => { resetDecision(); setOrdinal(event.target.value); }}>
              <option value="">{t("orchestration.rotationSelect")}</option>
              {range(0, 7)}
            </select>
          </label>
          <label className="block">{t("orchestration.closedMoved")}
            <select data-testid="backup-closed-moved" value={moved} className="taomni-input w-full"
              onChange={(event) => { resetDecision(); setMoved(event.target.value); }}>
              <option value="">{t("orchestration.rotationSelect")}</option>
              {range(0, 4)}
            </select>
          </label>
          <label className="block">{t("orchestration.closedPublished")}
            <select data-testid="backup-closed-published" value={published} className="taomni-input w-full"
              onChange={(event) => { resetDecision(); setPublished(event.target.value); }}>
              <option value="">{t("orchestration.rotationSelect")}</option>
              {range(1, 4)}
            </select>
          </label>
          <label className="block">{t("orchestration.closedGuarded")}
            <select data-testid="backup-closed-guarded" value={guarded} className="taomni-input w-full"
              onChange={(event) => { resetDecision(); setGuarded(event.target.value); }}>
              <option value="">{t("orchestration.rotationSelect")}</option>
              {range(0, 8)}
            </select>
          </label>
          {complete && !compatible && <p className="text-ui-warning" role="alert" data-testid="backup-closed-mismatch">
            {t("orchestration.closedMismatch")}
          </p>}
          {compatible && <>
            <label className="flex min-h-6 items-start gap-2">
              <input type="checkbox" className="taomni-checkbox" data-testid="backup-closed-original" checked={original}
                onChange={(event) => { setHistory(false); setOriginal(event.target.checked); }} />
              {t("orchestration.closedAttest")}
            </label>
            <label className="flex min-h-6 items-start gap-2">
              <input type="checkbox" className="taomni-checkbox" data-testid="backup-closed-history"
                disabled={!original} checked={history} onChange={(event) => setHistory(event.target.checked)} />
              {t("orchestration.closedHistory")}
            </label>
            {original && history && <div role="status" className="space-y-2" data-testid="backup-closed-next">
              <p>{t("orchestration.closedTarget")}</p>
              <code className="block select-text break-all">{start + "--agent-closed-member <id> --ordinal " + ordinal
                + " --moved-files " + moved + " --published-files " + published + " --guarded-files " + guarded
                + " --verified-original-journal --verified-read-only-history " + proof + " --confirm-review <review> --json"}</code>
            </div>}
          </>}
        </>}
        {Object.hasOwn(outcomes, result) && <p role="status" data-testid="backup-closed-next">
          {t(outcomes[result as keyof typeof outcomes])}
        </p>}
      </>}
    </div>
  );
}
