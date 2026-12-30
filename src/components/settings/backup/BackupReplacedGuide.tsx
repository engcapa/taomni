// Read-only desktop help. No real profile, role list, command arguments,
// review value or user evidence ever enters the renderer.
import { useState } from "react";
import { useT } from "../../../lib/i18n";

const choices = ["1", "2", "3"];
const sidecars = Array.from({ length: 10 }, (_, i) => String(i));

export function BackupReplacedGuide() {
  const t = useT();
  const [result, setResult] = useState("");
  const [families, setFamilies] = useState("");
  const [changed, setChanged] = useState("");
  const [removed, setRemoved] = useState("");
  const [order, setOrder] = useState(false);
  const [confirmed, setConfirmed] = useState(false);
  const eligible = result === "eligible";
  const count = choices.includes(families) ? Number(families) : 0;
  const primaries = choices.includes(changed) ? Number(changed) : 0;
  const mismatched = primaries > count || (sidecars.includes(removed) && Number(removed) > 3 * primaries);
  const possible = count > 0 && primaries > 0 && sidecars.includes(removed) && !mismatched;

  function resetReview() {
    setOrder(false);
    setConfirmed(false);
  }
  function resetNumbers(value: string) {
    setFamilies(value);
    setChanged("");
    setRemoved("");
    resetReview();
  }

  return (
    <div className="space-y-2 break-words" data-testid="backup-replaced-guide">
      <code className="block select-text break-all" data-testid="backup-replaced-command">
        {'taomni-cli orchestration profile-privacy --agent-replaced-members --profile-dir "<data-directory>" --json'}
      </code>
      <p>{t("orchestration.replacedMatch")}</p>
      <p>{t("orchestration.replacedRoles")}</p>
      <label className="block">{t("orchestration.journalLabel")}
        <select data-testid="backup-replaced-result" value={result} className="taomni-input w-full"
          onChange={(event) => { resetNumbers(""); setResult(event.target.value); }}>
          <option value="">{t("orchestration.journalChoose")}</option>
          <option value="eligible">{t("orchestration.journalEligible")}</option>
          <option value="blocked">{t("orchestration.replacedBlocked")}</option>
          <option value="changed">{t("orchestration.journalChanged")}</option>
          <option value="incomplete">{t("orchestration.journalIncomplete")}</option>
          <option value="applied">{t("orchestration.journalApplied")}</option>
          <option value="verified">{t("orchestration.journalVerified")}</option>
        </select>
      </label>
      {eligible && (
        <>
          <p>{t("orchestration.journalCompare")}</p>
          <p>{t("orchestration.replacedCounts")}</p>
          <label className="block">{t("orchestration.uncommittedFamilies")}
            <select data-testid="backup-replaced-families" value={families} className="taomni-input w-full"
              onChange={(event) => resetNumbers(event.target.value)}>
              <option value="">{t("orchestration.rotationSelect")}</option>
              {choices.map((n) => <option key={n} value={n}>{n}</option>)}
            </select>
          </label>
          <label className="block">{t("orchestration.replacedPrimaries")}
            <select data-testid="backup-replaced-primaries" value={changed} disabled={!count}
              className="taomni-input w-full" onChange={(event) => {
                setChanged(event.target.value);
                setRemoved("");
                resetReview();
              }}>
              <option value="">{t("orchestration.rotationSelect")}</option>
              {choices.map((n) => <option key={n} value={n}>{n}</option>)}
            </select>
          </label>
          <label className="block">{t("orchestration.replacedRemoved")}
            <select data-testid="backup-replaced-sidecars" value={removed} disabled={!primaries || primaries > count}
              className="taomni-input w-full" onChange={(event) => {
                setRemoved(event.target.value);
                resetReview();
              }}>
              <option value="">{t("orchestration.rotationSelect")}</option>
              {sidecars.map((n) => <option key={n} value={n}>{n}</option>)}
            </select>
          </label>
          {mismatched && (
            <p className="text-ui-warning" role="status" data-testid="backup-replaced-mismatch">
              {t("orchestration.replacedMismatch")}
            </p>
          )}
          {possible && (
            <>
              <label className="flex min-h-6 items-start gap-2">
                <input className="taomni-checkbox" data-testid="backup-replaced-order" type="checkbox"
                  checked={order} onChange={(event) => { setOrder(event.target.checked); setConfirmed(false); }} />
                {t("orchestration.replacedOrder")}
              </label>
              <label className="flex min-h-6 items-start gap-2">
                <input className="taomni-checkbox" data-testid="backup-replaced-confirm" type="checkbox"
                  disabled={!order} checked={confirmed} onChange={(event) => setConfirmed(event.target.checked)} />
                {t("orchestration.replacedConsent")}
              </label>
            </>
          )}
        </>
      )}
      {result && (!eligible || (possible && order && confirmed)) && (
        <div role="status" className="space-y-2" data-testid="backup-replaced-next">
          {eligible && (
            <p className="select-text break-all">{t("orchestration.replacedApprove", { changed, removed })}</p>
          )}
          {result === "blocked" && <p className="text-ui-warning">{t("orchestration.replacedBlockedHelp")}</p>}
          {result === "changed" && <p>{t("orchestration.journalChangedHelp")}</p>}
          {result === "incomplete" && <p className="text-ui-warning">{t("orchestration.journalIncompleteHelp")}</p>}
          {result === "applied" && <p>{t("orchestration.replacedApplied")}</p>}
          {result === "verified" && <p>{t("orchestration.replacedVerified")}</p>}
        </div>
      )}
    </div>
  );
}
