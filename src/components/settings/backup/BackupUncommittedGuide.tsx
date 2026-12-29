// The owner never enters a real path, restore ID, review token or data.
// The only effect here is to display the matching offline example.
import { useState } from "react";
import { useT } from "../../../lib/i18n";

function numbers(start: number, end: number) {
  return Array.from({ length: end - start + 1 }, (_, i) => String(start + i));
}

const familyOptions = numbers(1, 3);

export function BackupUncommittedGuide() {
  const t = useT();
  const [result, setResult] = useState("");
  const [count, setCount] = useState("");
  const [files, setFiles] = useState("");
  const [absent, setAbsent] = useState("");
  const [confirmed, setConfirmed] = useState(false);
  const eligible = result === "eligible";
  const families = familyOptions.includes(count) ? Number(count) : 0;
  const matching = families ? numbers(families, 4 * families) : [];
  const missing = families ? numbers(0, 3 * families) : [];
  const chosen = matching.includes(files) && missing.includes(absent);
  const exact = chosen && Number(files) + Number(absent) === 4 * families;

  function resetCounts(value: string) {
    setConfirmed(false);
    setFiles("");
    setAbsent("");
    setCount(value);
  }

  return (
    <div className="space-y-2 break-words" data-testid="backup-uncommitted-guide">
      <code className="block select-text break-all" data-testid="backup-uncommitted-command">
        {'taomni-cli orchestration profile-privacy --agent-uncommitted-members --profile-dir "<data-directory>" --json'}
      </code>
      <p>{t("orchestration.uncommittedMatch")}</p>
      <label className="block">{t("orchestration.journalLabel")}
        <select data-testid="backup-uncommitted-result" value={result} className="taomni-input w-full"
          onChange={(event) => { resetCounts(""); setResult(event.target.value); }}>
          <option value="">{t("orchestration.journalChoose")}</option>
          <option value="eligible">{t("orchestration.journalEligible")}</option>
          <option value="blocked">{t("orchestration.uncommittedBlocked")}</option>
          <option value="changed">{t("orchestration.journalChanged")}</option>
          <option value="incomplete">{t("orchestration.journalIncomplete")}</option>
          <option value="applied">{t("orchestration.journalApplied")}</option>
          <option value="verified">{t("orchestration.journalVerified")}</option>
        </select>
      </label>
      {eligible && (
        <>
          <p>{t("orchestration.journalCompare")}</p>
          <p>{t("orchestration.uncommittedCheck")}</p>
          <label className="block">{t("orchestration.uncommittedFamilies")}
            <select data-testid="backup-uncommitted-families" value={count} className="taomni-input w-full"
              onChange={(event) => resetCounts(event.target.value)}>
              <option value="">{t("orchestration.rotationSelect")}</option>
              {familyOptions.map((n) => <option key={n} value={n}>{n}</option>)}
            </select>
          </label>
          <label className="block">{t("orchestration.uncommittedFiles")}
            <select data-testid="backup-uncommitted-matched" value={files} disabled={!families}
              className="taomni-input w-full" onChange={(event) => {
                setConfirmed(false);
                setAbsent("");
                setFiles(event.target.value);
              }}>
              <option value="">{t("orchestration.rotationSelect")}</option>
              {matching.map((n) => <option key={n} value={n}>{n}</option>)}
            </select>
          </label>
          <label className="block">{t("orchestration.uncommittedAbsent")}
            <select data-testid="backup-uncommitted-absent" value={absent} disabled={!families}
              className="taomni-input w-full" onChange={(event) => {
                setConfirmed(false);
                setAbsent(event.target.value);
              }}>
              <option value="">{t("orchestration.rotationSelect")}</option>
              {missing.map((n) => <option key={n} value={n}>{n}</option>)}
            </select>
          </label>
          {chosen && !exact && (
            <p className="text-ui-warning" role="status" data-testid="backup-uncommitted-mismatch">
              {t("orchestration.uncommittedMismatch")}
            </p>
          )}
          {exact && (
            <label className="flex min-h-6 items-start gap-2">
              <input className="taomni-checkbox" data-testid="backup-uncommitted-confirm"
                type="checkbox" checked={confirmed} onChange={(event) => setConfirmed(event.target.checked)} />
              {t("orchestration.uncommittedConsent")}
            </label>
          )}
        </>
      )}
      {result && (!eligible || (exact && confirmed)) && (
        <div role="status" className="space-y-2" data-testid="backup-uncommitted-next">
          {eligible && (
            <p className="select-text break-all">{t("orchestration.uncommittedApprove", { files, absent })}</p>
          )}
          {result === "blocked" && <p className="text-ui-warning">{t("orchestration.uncommittedBlockedHelp")}</p>}
          {result === "changed" && <p>{t("orchestration.journalChangedHelp")}</p>}
          {result === "incomplete" && <p className="text-ui-warning">{t("orchestration.journalIncompleteHelp")}</p>}
          {result === "applied" && <p>{t("orchestration.uncommittedAppliedHelp")}</p>}
          {result === "verified" && <p>{t("orchestration.uncommittedVerifiedHelp")}</p>}
        </div>
      )}
    </div>
  );
}
