// Instructions only. The original login must confirm the exact member
// against the offline preview after closing every running instance.
import { useState } from "react";
import { useT } from "../../../lib/i18n";
import { BackupStagedCopyChoice } from "./BackupStagedCopyChoice";

const phases = ["unchanged", "replacing", "committed"] as const;
type Phase = typeof phases[number];

export function BackupOriginalCopies() {
  const t = useT();
  const [selected, setSelected] = useState("");
  const phase = phases.find((value) => value === selected);
  return (
    <div className="space-y-2 break-words" data-testid="backup-original-guide">
      <label className="block">{t("orchestration.originalCopyState")}
        <select className="taomni-input w-full" data-testid="backup-original-state" value={selected}
          onChange={(event) => setSelected(event.target.value)}>
          <option value="">{t("orchestration.journalChoose")}</option>
          <option value="unchanged">{t("orchestration.originalCopyUnchanged")}</option>
          <option value="replacing">{t("orchestration.originalCopyReplacing")}</option>
          <option value="committed">{t("orchestration.originalCopyCommitted")}</option>
        </select>
      </label>
      {phase && <Counts key={phase} phase={phase} />}
    </div>
  );
}

function Counts({ phase }: { phase: Phase }) {
  const t = useT();
  const [counts, setCounts] = useState<number[]>([]);
  const [verified, setVerified] = useState(false);
  const [rolling, numbered, replaced = 0, removed = 0] = counts;
  const replacing = phase === "replacing";
  const prefix = " --original-state " + phase;
  const verifiedCounts = counts.length === (replacing ? 4 : 2);

  function field(index: number, min: number, max: number) {
    const options = Array.from({ length: max - min + 1 }, (_, n) => n + min);
    return {
      className: "taomni-input w-full",
      value: counts[index] ?? "",
      disabled: index > counts.length,
      onChange: (event: React.ChangeEvent<HTMLSelectElement>) => {
        const next = counts.slice(0, index);
        const value = options.find((n) => String(n) === event.target.value);
        if (value !== undefined && next.length === index) next.push(value);
        setCounts(next);
        setVerified(false);
      },
      children: <>
        <option value="">{t("orchestration.rotationSelect")}</option>
        {options.map((n) => <option key={n} value={n}>{n}</option>)}
      </>,
    };
  }

  return (
    <>
      <code className="block select-text break-all" data-testid="backup-original-preview">
        {"taomni-cli orchestration profile-privacy --agent-original-copies" + prefix
          + ' --profile-dir "<data-directory>" --json'}
      </code>
      <p>{t("orchestration.originalCopyCheck", { phase })}</p>
      <p className="text-ui-warning" data-testid="backup-original-stop">{t("orchestration.originalCopyDenied")}</p>
      <label className="block">{t("orchestration.originalCopyRolling")}
        <select data-testid="backup-original-rolling" {...field(0, 1, 4)} />
      </label>
      <label className="block">{t("orchestration.originalCopyNumbered")}
        <select data-testid="backup-original-numbered" {...field(1, 1, 12)} />
      </label>
      {replacing && <>
        <p>{t("orchestration.originalCopyPrefix")}</p>
        <label className="block">{t("orchestration.originalCopyReplaced")}
          <select data-testid="backup-original-replaced" {...field(2, 1, Math.min(3, numbered ?? 0))} />
        </label>
        <label className="block">{t("orchestration.originalCopyRemoved")}
          <select data-testid="backup-original-removed" {...field(3, 0, Math.min(3 * replaced, (numbered ?? 0) - replaced))} />
        </label>
      </>}
      <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="backup-original-intent"
          disabled={!verifiedCounts} checked={verified} onChange={(e) => setVerified(e.target.checked)} />
        {t("orchestration.originalCopyIntent")}
      </label>
      {verifiedCounts && verified && <BackupStagedCopyChoice original={{ rolling }}
        args={prefix + ` <id> --rolling-files ${rolling} --numbered-files ${numbered}`
          + ` --replaced-primaries ${replaced} --removed-sidecars ${removed} --verified-original-intent`} />}
    </>
  );
}
