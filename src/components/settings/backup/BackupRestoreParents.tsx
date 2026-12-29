import { useRef, useState } from "react";
import { useT } from "../../../lib/i18n";
import { previousPageSize, type RestoreParentEntry, type RestoreParentHistory } from "../../../lib/backupPreviousAgents";
import { Button } from "../../ui/Button";

function Details({ entry }: { entry: RestoreParentEntry }) {
  const t = useT();
  return (
    <div data-testid="backup-parent-detail" className="space-y-2 break-words text-xs">
      <p className="select-text break-all font-mono">{entry.id}</p>
      <p>{t("orchestration.previousDatabase", { bytes: entry.databaseBytes })}</p>
      <p className="select-text break-all">{t("orchestration.previousMembers", { files: entry.files.join(" · ") })}</p>
      <p>{t("orchestration.parentGuards", { count: entry.numberedFiles, bytes: entry.numberedBytes })}</p>
      {entry.changeDirectory ? (
        <div data-testid="backup-parent-guide" className="space-y-2">
          <p className="text-ui-warning" role="status">{t("orchestration.parentChange")}</p>
          <p>{t("orchestration.parentOrigin")}</p>
          <p>{t("orchestration.previousOffline")}</p>
          <code data-testid="backup-parent-command" className="block select-text break-all">
            {"taomni-cli orchestration profile-privacy --agent-restore-parent " + entry.id + ' --profile-dir "<data-directory>" --json'}
          </code>
          <p className="select-text break-words">{t("orchestration.parentVerify")}</p>
          <p>{t("orchestration.parentRestart")}</p>
        </div>
      ) : (
        <p data-testid="backup-parent-private" role="status">{t("orchestration.parentPrivate")}</p>
      )}
    </div>
  );
}

export function BackupRestoreParents({ report }: { report: RestoreParentHistory }) {
  const t = useT();
  const choice = useRef<HTMLSelectElement>(null);
  const [first, setFirst] = useState(0);
  const [selected, setSelected] = useState("");
  if (report.backupsReadShared) {
    return <p data-testid="backup-parent-root" role="status" className="text-ui-warning">{t("orchestration.parentRoot")}</p>;
  }
  const total = report.parents.length;
  const entries = report.parents.slice(first, first + previousPageSize);
  const current = entries.find((entry) => entry.id === selected);
  const move = (to: number) => {
    setSelected("");
    setFirst(to);
    choice.current?.focus();
  };
  return (
    <div className="space-y-2">
      <p data-testid="backup-parent-summary" role="status">{t("orchestration.parentSummary", {
        count: total, empty: report.empty, prior: report.needsPrevious, blocked: report.blocked,
      })}</p>
      {report.needsPrevious > 0 && (
        <p data-testid="backup-parent-prior" className="text-ui-warning">{t("orchestration.parentPrior")}</p>
      )}
      {(report.empty > 0 || report.blocked > 0) && (
        <p data-testid="backup-parent-blocked" className="text-ui-warning">{t("orchestration.parentBlocked")}</p>
      )}
      {total > 0 && (
        <label className="block text-xs">{t("orchestration.parentSelect")}
          <select data-testid="backup-parent-choice" ref={choice} className="taomni-input w-full" value={selected}
            onChange={(event) => setSelected(event.target.value)}>
            <option value="">{t("orchestration.parentChoose")}</option>
            {entries.map((entry) => <option key={entry.id} value={entry.id}>
              {entry.id} · {t("orchestration.previousSize", { bytes: entry.databaseBytes })}
            </option>)}
          </select>
        </label>
      )}
      {total > previousPageSize && (
        <div className="flex flex-wrap items-center gap-2">
          <Button data-testid="backup-parent-back" disabled={!first} onClick={() => move(first - previousPageSize)}>
            {t("orchestration.previousBack")}
          </Button>
          <span data-testid="backup-parent-page" role="status">{t("orchestration.parentPage", {
            first: first + 1, last: first + entries.length, count: total,
          })}</span>
          <Button data-testid="backup-parent-next" disabled={first + entries.length >= total} onClick={() => move(first + previousPageSize)}>
            {t("orchestration.previousNext")}
          </Button>
        </div>
      )}
      {current && <Details key={current.id} entry={current} />}
    </div>
  );
}
