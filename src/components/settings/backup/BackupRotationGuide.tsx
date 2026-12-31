// Only counts already observed by the owner are used to explain the
// offline command. No pathname, approval, file or clipboard is read.
import { useState } from "react";
import { useT } from "../../../lib/i18n";
import { BackupRotatingCopies } from "./BackupRotatingCopies";

export function BackupRotationGuide() {
  const t = useT();
  const [result, setResult] = useState("");
  const [total, setTotal] = useState(0);
  const [steps, setSteps] = useState(0);
  const eligible = result === "eligible";
  const exact = Number.isInteger(total) && total >= 2 && total <= 8
    && Number.isInteger(steps) && steps > 0 && steps < total;

  return (
    <div data-testid="backup-rotation-guide" className="space-y-2 break-words">
      <code className="block select-text break-all" data-testid="backup-rotation-command">
        {'taomni-cli orchestration profile-privacy --agent-rotating-members --profile-dir "<data-directory>" --json'}
      </code>
      <p>{t("orchestration.rotationOrder")}</p>
      <p>{t("orchestration.rotationLists")}</p>
      <label className="block">{t("orchestration.journalLabel")}
        <select data-testid="backup-rotation-result" className="taomni-input w-full" value={result}
          onChange={(event) => {
            setSteps(0);
            setTotal(0);
            setResult(event.target.value);
          }}>
          <option value="">{t("orchestration.journalChoose")}</option>
          <option value="eligible">{t("orchestration.journalEligible")}</option>
          <option value="copies">{t("orchestration.rotatingCopies")}</option>
          <option value="blocked">{t("orchestration.rotationBlocked")}</option>
          <option value="changed">{t("orchestration.journalChanged")}</option>
          <option value="incomplete">{t("orchestration.journalIncomplete")}</option>
          <option value="applied">{t("orchestration.journalApplied")}</option>
          <option value="verified">{t("orchestration.journalVerified")}</option>
        </select>
      </label>
      {eligible && (
        <>
          <p>{t("orchestration.journalCompare")}</p>
          <p>{t("orchestration.rotationCheck")}</p>
          <label className="block">{t("orchestration.rotationTotal")}
            <select className="taomni-input w-full" value={total} data-testid="backup-rotation-total"
              onChange={(event) => {
                setSteps(0);
                setTotal(Number(event.target.value));
              }}>
              <option value={0}>{t("orchestration.rotationSelect")}</option>
              {[2, 3, 4, 5, 6, 7, 8].map((count) => <option key={count} value={count}>{count}</option>)}
            </select>
          </label>
          <label className="block">{t("orchestration.rotationDone")}
            <select className="taomni-input w-full" value={steps} data-testid="backup-rotation-done"
              disabled={!total} onChange={(event) => setSteps(Number(event.target.value))}>
              <option value={0}>{t("orchestration.rotationSelect")}</option>
              {[1, 2, 3, 4, 5, 6, 7].filter((n) => n < total).map((n) => <option key={n} value={n}>{n}</option>)}
            </select>
          </label>
        </>
      )}
      {result === "copies" && <BackupRotatingCopies />}
      {result && result !== "copies" && (!eligible || exact) && (
        <div data-testid="backup-rotation-next" className="space-y-2" role="status">
          {eligible && <p className="select-text break-all">{t("orchestration.rotationApprove", { steps })}</p>}
          {result === "blocked" && <p className="text-ui-warning">{t("orchestration.rotationBlockedHelp")}</p>}
          {result === "changed" && <p>{t("orchestration.journalChangedHelp")}</p>}
          {result === "incomplete" && <p className="text-ui-warning">{t("orchestration.journalIncompleteHelp")}</p>}
          {result === "applied" && <p>{t("orchestration.rotationAppliedHelp")}</p>}
          {result === "verified" && <p>{t("orchestration.rotationVerifiedHelp")}</p>}
        </div>
      )}
    </div>
  );
}
