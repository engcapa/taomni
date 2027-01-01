import { useId, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import type { CheckpointCoverage, SkipReason } from "../../lib/orchestration/checkpointCoverage";
import { Button } from "../ui/Button";

const pageSize = 5;
const labels = {
  oversized: "orchestration.checkpointSize",
  lfs: "orchestration.checkpointLfs",
  symlink: "orchestration.checkpointSymlink",
  submodule: "orchestration.checkpointSubmodule",
  unreadable: "orchestration.checkpointUnreadable",
  unrepresentable: "orchestration.checkpointUnrepresentable",
  index_error: "orchestration.checkpointIndex",
  index_remove_error: "orchestration.checkpointRemoval",
  other: "orchestration.checkpointOther",
} as const satisfies Record<SkipReason, string>;

function SkippedEntries({ report }: { report: CheckpointCoverage }) {
  const t = useT();
  const [reason, setReason] = useState("");
  const [page, setPage] = useState(0);
  const selectId = useId();
  const previous = useRef<HTMLButtonElement>(null);
  const next = useRef<HTMLButtonElement>(null);
  const moving = useRef<HTMLButtonElement | null>(null);
  const group = report.groups.find((entry) => entry.reason === reason);
  const paths = group ? report.paths.filter((item) => item.reason === group.reason) : report.paths;
  const hidden = (group?.count ?? report.skipped) - paths.length;
  const pages = Math.ceil(paths.length / pageSize);
  const offset = page * pageSize;

  function move(source: HTMLButtonElement, target: number) {
    if (source === source.ownerDocument.activeElement) moving.current = source;
    setPage(target);
  }

  useLayoutEffect(() => {
    const source = moving.current;
    moving.current = null;
    if (!source?.disabled) return;
    const doc = source.ownerDocument;
    if (doc.activeElement !== source && doc.activeElement !== doc.body) return;
    const focus = source === next.current ? previous.current : next.current;
    focus?.focus({ preventScroll: true });
  }, [page]);

  return <div className="min-w-0 space-y-2">
    <label htmlFor={selectId}>{t("orchestration.checkpointReason")}</label>
    <select id={selectId} className="taomni-input w-full" data-testid="fleet-checkpoint-reason"
      value={reason} onChange={(event) => { setReason(event.currentTarget.value); setPage(0); }}>
      <option value="">{t("orchestration.checkpointReasons")} · {report.skipped}</option>
      {report.groups.map((entry) => <option key={entry.reason} value={entry.reason}>
        {t(labels[entry.reason])} · {entry.count}
      </option>)}
    </select>
    <p>{t("orchestration.checkpointVisibility")}</p>
    <div data-testid="fleet-checkpoint-gaps" className="min-w-0 space-y-1">
      <p role="status">
        {t("orchestration.checkpointHidden", { count: hidden })}
        {!!pages && " · " + t("orchestration.checkpointPages", { count: paths.length, page: page + 1, pages })}
      </p>
      {!!pages && <ul className="space-y-1">
        {paths.slice(offset, offset + pageSize).map((item, index) => <li key={offset + index}>
          {t(labels[item.reason])} · <code className="break-all">{item.path}</code>
        </li>)}
      </ul>}
      {pages > 1 && <div className="flex flex-wrap gap-2">
        <Button data-testid="fleet-checkpoint-prev" ref={previous} disabled={!page}
          onClick={(event) => move(event.currentTarget, page - 1)}>{t("orchestration.checkpointPrev")}</Button>
        <Button data-testid="fleet-checkpoint-next" ref={next} disabled={page + 1 >= pages}
          onClick={(event) => move(event.currentTarget, page + 1)}>{t("orchestration.checkpointNext")}</Button>
      </div>}
    </div>
  </div>;
}

export function FleetCheckpointCoverage({ report, readOnly }: { report: CheckpointCoverage; readOnly: boolean }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const title = useId();
  const details = useId();
  return <section data-testid="fleet-checkpoint-coverage" aria-labelledby={title} className="min-w-0 space-y-2">
    <p id={title} className="font-semibold" role="status">
      {report.skipped ? t("orchestration.checkpointPartial", { count: report.skipped }) : t("orchestration.checkpointFull")}
    </p>
    {readOnly && <p role="status">{t("orchestration.checkpointReadOnly")}</p>}
    {!!report.skipped && <p>{t("orchestration.checkpointImpact")}</p>}
    <p>{t("orchestration.checkpointCandidates", { count: report.candidates })} · {t("orchestration.checkpointCandidateHint")}</p>
    {report.turn && <p>{report.reference ? t("orchestration.checkpointOriginalRef") : t("orchestration.checkpointOriginalTurn")}
      {" · "}<code className="break-all">{report.reference ?? report.turn}</code></p>}
    <p>{t("orchestration.checkpointOriginalTree")} · <code className="break-all">{report.treeOid}</code></p>
    {!!report.skipped && <>
      <Button data-testid="fleet-checkpoint-inspect" aria-expanded={open} aria-controls={details}
        onClick={() => setOpen(!open)}>
        {open ? t("orchestration.checkpointHide") : t("orchestration.checkpointInspect")}
      </Button>
      <div id={details} hidden={!open}>{open && <SkippedEntries report={report} />}</div>
    </>}
  </section>;
}
