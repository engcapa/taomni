import { type ChangeEvent, useState } from "react";
import { useT } from "../../../lib/i18n";
import { BackupStagedCopyChoice } from "./BackupStagedCopyChoice";

const counts = [0, 1, 2, 3, 4];
const sidecars = ["-wal", "-shm", "-journal"].map((suffix) => "orchestration.db" + suffix);

export function BackupRotatingCopies() {
  const t = useT();
  const [values, setValues] = useState<number[]>([]);
  const [agreed, setAgreed] = useState(false);
  const [moved, left, published, pending] = values;
  const options = [
    counts,
    moved ? counts.slice(0, 5 - moved) : [0],
    left ? [0] : counts.slice(moved ? 0 : 1, 4),
    counts.slice(1, 5 - published),
  ];
  const ready = values.length === 4 && values.every((value, i) => options[i].includes(value));

  function choose(index: number, raw: string) {
    const next = values.slice(0, index);
    const value = options[index].find((n) => String(n) === raw);
    if (next.length === index && value !== undefined) next.push(value);
    setAgreed(false);
    setValues(next);
  }

  function field(index: number) {
    return {
      className: "taomni-input w-full",
      value: values[index] ?? "",
      disabled: index > values.length,
      onChange: (e: ChangeEvent<HTMLSelectElement>) => choose(index, e.target.value),
      children: <>
        <option value="">{t("orchestration.rotationSelect")}</option>
        {options[index].map((n) => <option key={n} value={n}>{n}</option>)}
      </>,
    };
  }

  // Moves start with the old primary, publication ends with the new one.
  // Offer only names possible at these counts. The CLI pins the actual set.
  const previous = moved ? ["orchestration.db", ...(moved > 1 ? sidecars.slice(0, 3 - left) : [])] : [];
  const rolling = left ? sidecars.slice(moved - 1) : published ? sidecars.slice(pending - 1) : [];

  return (
    <div className="space-y-2 break-words" data-testid="backup-rotation-copies">
      <p>{t("orchestration.rotatingScope")}</p>
      <code className="block select-text break-all" data-testid="backup-rotation-preview">
        {'taomni-cli orchestration profile-privacy --agent-rotating-copies --profile-dir "<data-directory>" --json'}
      </code>
      <p>{t("orchestration.rotatingCheck")}</p>
      <label className="block">{t("orchestration.rotatingMoved")}
        <select data-testid="backup-rotation-moved" {...field(0)} />
      </label>
      <label className="block">{t("orchestration.rotatingLeft")}
        <select data-testid="backup-rotation-left" {...field(1)} />
      </label>
      <label className="block">{t("orchestration.rotatingPublished")}
        <select data-testid="backup-rotation-published" {...field(2)} />
      </label>
      <label className="block">{t("orchestration.rotatingPending")}
        <select data-testid="backup-rotation-pending" {...field(3)} />
      </label>
      {ready && <p role="status" data-testid="backup-rotation-position">
        {t("orchestration.rotatingPosition", { done: moved + published, total: moved + left + published + pending })}
        {" "}{t(left ? "orchestration.rotatingSuffix" : published
          ? "orchestration.rotatingPrefix" : "orchestration.rotatingGap")}
      </p>}
      <label className="flex min-h-6 items-start gap-2">
        <input className="taomni-checkbox" type="checkbox" data-testid="backup-rotation-intent"
          disabled={!ready} checked={agreed} onChange={(e) => setAgreed(e.target.checked)} />
        {t("orchestration.rotatingIntent")}
      </label>
      {ready && agreed && <BackupStagedCopyChoice rotation={{ previous, rolling, oldSuffix: left > 0 }}
        args={` <id> --moved-files ${moved} --remaining-old ${left} --published-files ${published}`
          + ` --pending-files ${pending} --verified-original-intent`} />}
    </div>
  );
}
