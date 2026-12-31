// The owner compares an independent restore record with a fresh CLI preview.
// Keep neither the restore ID nor any approval material in the WebView.
import { useState } from "react";
import { useT } from "../../../lib/i18n";
import { BackupStagedCopyChoice } from "./BackupStagedCopyChoice";

const agentCounts = [0, 1, 2, 3, 4];

export function BackupPublishedCopies() {
  const t = useT();
  const [moved, setMoved] = useState("");
  const [published, setPublished] = useState("");
  const [companions, setCompanions] = useState("");
  const [intent, setIntent] = useState(false);
  const previousKnown = /^[0-4]$/.test(moved);
  const bothKnown = previousKnown && /^[1-4]$/.test(published);
  const exact = bothKnown && /^[0-8]$/.test(companions);
  const args = " <id> --moved-files " + moved + " --published-files " + published
    + " --published-companions " + companions + " --verified-original-intent";
  return (
    <div className="space-y-2" data-testid="backup-published-copies">
      <p>{t("orchestration.publicationCopiesScope")}</p>
      <code className="block select-text break-all" data-testid="backup-published-preview">
        {'taomni-cli orchestration profile-privacy --agent-published-copies --profile-dir "<data-directory>" --json'}
      </code>
      <p>{t("orchestration.publicationCopiesCompare")}</p>
      <label className="block">{t("orchestration.publicationMoved")}
        <select data-testid="backup-published-previous" className="taomni-input w-full" value={moved}
          onChange={(event) => {
            setMoved(event.target.value);
            setPublished("");
            setCompanions("");
            setIntent(false);
          }}>
          <option value="">{t("orchestration.rotationSelect")}</option>
          {agentCounts.map((n) => <option key={n} value={n}>{n}</option>)}
        </select>
      </label>
      <label className="block">{t("orchestration.publicationPublished")}
        <select data-testid="backup-published-rolling" className="taomni-input w-full" value={published}
          disabled={!previousKnown} onChange={(event) => {
            setPublished(event.target.value);
            setCompanions("");
            setIntent(false);
          }}>
          <option value="">{t("orchestration.rotationSelect")}</option>
          {agentCounts.slice(1).map((n) => <option key={n} value={n}>{n}</option>)}
        </select>
      </label>
      <label className="block">{t("orchestration.publicationCopiesCompanions")}
        <select data-testid="backup-published-companions" className="taomni-input w-full" value={companions}
          disabled={!bothKnown} onChange={(event) => { setCompanions(event.target.value); setIntent(false); }}>
          <option value="">{t("orchestration.rotationSelect")}</option>
          {[...agentCounts, 5, 6, 7, 8].map((n) => <option key={n} value={n}>{n}</option>)}
        </select>
      </label>
      <label className="flex min-h-6 items-start gap-2">
        <input className="taomni-checkbox" type="checkbox" data-testid="backup-published-intent" checked={intent}
          disabled={!exact} onChange={(event) => setIntent(event.target.checked)} />
        {t("orchestration.publicationCopiesIntent")}
      </label>
      {exact && intent && <BackupStagedCopyChoice key={args} args={args}
        publication={{ moved: Number(moved), published: Number(published) }} />}
    </div>
  );
}
