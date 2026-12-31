// Explain the exact offline owner action. No pathname, historical bytes,
// approval token, process or privileged command reaches the renderer.
import { useState } from "react";
import { useT } from "../../../lib/i18n";
import { BackupPublishedCopies } from "./BackupPublishedCopies";

export function BackupPublishedGuide() {
  const t = useT();
  const [result, setResult] = useState("");
  const [moved, setMoved] = useState("");
  const [published, setPublished] = useState("");
  const eligible = result === "eligible";
  const haveOld = /^[0-4]$/.test(moved);
  const exact = haveOld && /^[1-4]$/.test(published);

  return (
    <div className="space-y-2 break-words" data-testid="backup-published-guide">
      <code className="block select-text break-all" data-testid="backup-published-command">
        {'taomni-cli orchestration profile-privacy --agent-published-members --profile-dir "<data-directory>" --json'}
      </code>
      <p>{t("orchestration.publicationOrder")}</p>
      <p>{t("orchestration.publicationGuarded")}</p>
      <label className="block">{t("orchestration.journalLabel")}
        <select data-testid="backup-published-result" value={result} className="taomni-input w-full"
          onChange={(event) => {
            setMoved("");
            setPublished("");
            setResult(event.target.value);
          }}>
          <option value="">{t("orchestration.journalChoose")}</option>
          <option value="eligible">{t("orchestration.journalEligible")}</option>
          <option value="copies">{t("orchestration.publicationCopies")}</option>
          <option value="blocked">{t("orchestration.publicationBlocked")}</option>
          <option value="changed">{t("orchestration.journalChanged")}</option>
          <option value="incomplete">{t("orchestration.journalIncomplete")}</option>
          <option value="applied">{t("orchestration.journalApplied")}</option>
          <option value="verified">{t("orchestration.journalVerified")}</option>
        </select>
      </label>
      {eligible && <>
        <p>{t("orchestration.journalCompare")}</p>
        <p>{t("orchestration.publicationCheck")}</p>
        <label className="block">{t("orchestration.publicationMoved")}
          <select data-testid="backup-published-moved" className="taomni-input w-full" value={moved}
            onChange={(event) => { setMoved(event.target.value); setPublished(""); }}>
            <option value="">{t("orchestration.rotationSelect")}</option>
            {[0, 1, 2, 3, 4].map((num) => <option key={num} value={num}>{num}</option>)}
          </select>
        </label>
        <label className="block">{t("orchestration.publicationPublished")}
          <select data-testid="backup-published-count" className="taomni-input w-full" disabled={!haveOld}
            value={published} onChange={(event) => setPublished(event.target.value)}>
            <option value="">{t("orchestration.rotationSelect")}</option>
            {[1, 2, 3, 4].map((num) => <option key={num} value={num}>{num}</option>)}
          </select>
        </label>
      </>}
      {result === "copies" && <BackupPublishedCopies />}
      {result && result !== "copies" && (!eligible || exact) && (
        <div role="status" className="space-y-2" data-testid="backup-published-next">
          {eligible && <p className="select-text break-all">{t("orchestration.publicationApprove", { moved, published })}</p>}
          {result === "blocked" && <p className="text-ui-warning">{t("orchestration.publicationBlockedHelp")}</p>}
          {result === "changed" && <p>{t("orchestration.journalChangedHelp")}</p>}
          {result === "incomplete" && <p className="text-ui-warning">{t("orchestration.journalIncompleteHelp")}</p>}
          {result === "applied" && <p>{t("orchestration.publicationAppliedHelp")}</p>}
          {result === "verified" && <p>{t("orchestration.publicationVerifiedHelp")}</p>}
        </div>
      )}
    </div>
  );
}
