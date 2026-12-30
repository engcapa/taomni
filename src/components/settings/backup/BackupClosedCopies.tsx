import { useState } from "react";
import { useT } from "../../../lib/i18n";
import { BackupStagedCopyChoice } from "./BackupStagedCopyChoice";

// Only fixed placeholders leave this guide. Each change of inventory
// clears the local acknowledgements and any previous family selection.
export function BackupClosedCopies() {
  const t = useT();
  const [count, setCount] = useState("");
  const [checked, setChecked] = useState(false);
  const known = ["1", "2", "3"].includes(count);
  const args = " <id> --staged-files " + count + " --commit-sha256 <original> --stage-sha256 <paired>"
    + " --cleanup-sha256 <completed> --verified-independent-record";
  return (
    <div className="space-y-2 break-words" data-testid="backup-closed-copies">
      <p>{t("orchestration.closedCopyRecords")}</p>
      <p className="text-ui-warning">{t("orchestration.closedCopyLimit")}</p>
      <label className="block">{t("orchestration.closedCopyCount")}
        <select className="taomni-input w-full" data-testid="backup-closed-count" value={count}
          onChange={(event) => { setChecked(false); setCount(event.target.value); }}>
          <option value="">{t("orchestration.rotationSelect")}</option>
          <option value="1">{t("orchestration.closedCopyOne")}</option>
          <option value="2">{t("orchestration.closedCopyTwo")}</option>
          <option value="3">{t("orchestration.closedCopyThree")}</option>
        </select>
      </label>
      {known && <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="backup-closed-cleared"
          checked={checked} onChange={(event) => setChecked(event.target.checked)} />
        {t("orchestration.closedCopyAttest")}
      </label>}
      {known && checked && <>
        <code className="block select-text break-all" data-testid="backup-closed-preview">
          {"taomni-cli orchestration profile-privacy --closed-copies" + args + ' --profile-dir "<data-directory>" --json'}
        </code>
        <p>{t("orchestration.closedCopyInspect")}</p>
        <BackupStagedCopyChoice key={count} args={args} closed />
      </>}
    </div>
  );
}
