import { useState } from "react";
import { getLocale, useT } from "../../lib/i18n";
import {
  compareConflicts, dismissConflicts, inspectConflicts, type ConflictInspection, type ConflictReport,
  type ConflictEntry, type ConflictScope, type Side, type Unmerged,
} from "../../lib/orchestration/retainedConflicts";
import type { IndexDetail } from "../../lib/orchestration/extendedIndex";
import type { Protected } from "../../lib/orchestration/retainedCheckout";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";
import { reasonKeys } from "./retainedReasons";
import { useCheckoutReview, type CheckoutReviewProps } from "./useCheckoutReview";

const modeNames = {
  index: "orchestration.conflictIndex",
  merge: "orchestration.conflictMerge",
  multiMerge: "orchestration.conflictMulti",
  multiMergeAuto: "orchestration.conflictMultiAuto",
  autoMerge: "orchestration.conflictAuto",
  cherryPick: "orchestration.conflictPick",
  cherryPickAuto: "orchestration.conflictPickAuto",
  revert: "orchestration.conflictUndo",
  revertAuto: "orchestration.conflictUndoAuto",
} as const satisfies Record<ConflictScope["conflicts"]["mode"], string>;
const ordinary = {
  ordinary: "orchestration.indexCompressedOrdinary",
  skipped: "orchestration.indexCompressedSkipped",
  intent: "orchestration.indexCompressedIntent",
  disk: "orchestration.indexCompressedDisk",
} as const satisfies Record<IndexDetail["role"], string>;
const states = {
  unchanged: "orchestration.indexCompressedSame",
  contentOnly: "orchestration.indexCompressedContent",
  modeOnly: "orchestration.indexCompressedMode",
  contentAndMode: "orchestration.indexCompressedBoth",
  indexOnly: "orchestration.conflictOnly",
  absent: "orchestration.conflictAbsent",
  present: "orchestration.indexCompressedPresent",
  missing: "orchestration.indexCompressedMissing",
  diskOnly: "orchestration.indexCompressedOutside",
} as const satisfies Record<IndexDetail["state"] | Side, string>;

const warning = {
  ...reasonKeys,
  unsupported: "orchestration.conflictUnsupported",
  limit: "orchestration.conflictLimit",
  identity: "orchestration.conflictIdentity",
  unverified: "orchestration.conflictOriginal",
  partial: "orchestration.conflictIncomplete",
  missing: "orchestration.conflictIncomplete",
  conflict: "orchestration.conflictUnsupported",
};

function date(ms: number) {
  return new Date(ms).toLocaleString(getLocale());
}

function family(entry: Unmerged) {
  if (entry.base === "absent") return "orchestration.conflictAdd";
  if (entry.ours === "absent") return "orchestration.conflictNoOurs";
  if (entry.theirs === "absent") return "orchestration.conflictNoTheirs";
  return "orchestration.conflictBoth";
}

function Line({ entry }: { entry: ConflictEntry }) {
  const t = useT();
  if (entry.role !== "unmerged") return <p>{t("orchestration.indexCompressedRow", {
    position: entry.position, role: t(ordinary[entry.role]), state: t(states[entry.state]),
  })}</p>;
  return <>
    <h5 className="font-semibold">{t(family(entry), { position: entry.position })}</h5>
    <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1">
      <dt>{t("orchestration.conflictBase")}</dt>
      <dd>{t(states[entry.base])}</dd>
      <dt>{t("orchestration.conflictOurs")}</dt>
      <dd>{t(states[entry.ours])}</dd>
      <dt>{t("orchestration.conflictTheirs")}</dt>
      <dd>{t(states[entry.theirs])}</dd>
    </dl>
  </>;
}

// Navigation only changes the projection of this already verified receipt.
// It cannot fetch more objects, run a command or authorize another action.
const size = 4;
function Summary({ report, disabled }: { report: ConflictReport; disabled: boolean }) {
  const t = useT();
  const [offset, setOffset] = useState(0);
  const { entries, files, bytes } = report;
  const pages = Array.from({ length: Math.ceil(entries.length / size) }, (_, i) => i * size);
  const missing = entries.filter((e) => e.role === "unmerged"
    && (e.base === "indexOnly" || e.ours === "indexOnly")).length;
  return <section className="space-y-2" data-testid="fleet-conflict-report">
    <p role="status">{t("orchestration.conflictChecked", {
      at: date(report.comparedAtMs), files, bytes, missing,
    })}</p>
    <p>{t("orchestration.conflictOrder")}</p>
    {pages.length > 1 && <label className="block">
      {t("orchestration.indexCompressedPage")}
      <select data-testid="fleet-conflict-range" className="taomni-input w-full" value={offset} disabled={disabled}
        onChange={(event) => {
          const selected = Number(event.target.value);
          if (pages.includes(selected)) setOffset(selected);
        }}>
        {pages.map((n) => <option key={n} value={n}>{t("orchestration.indexCompressedRange", {
          first: n + 1, last: Math.min(entries.length, n + size),
        })}</option>)}
      </select>
    </label>}
    <ol aria-live="polite" data-testid="fleet-conflict-entries" className="space-y-2">
      {entries.slice(offset, offset + size).map((entry) => <li key={entry.position} value={entry.position}
        className="space-y-1 rounded border border-[var(--taomni-card-border)] p-2">
        <Line entry={entry} />
      </li>)}
    </ol>
    <p className="text-[var(--taomni-warning-text)]" data-testid="fleet-conflict-preserve">{t("orchestration.conflictNext")}</p>
  </section>;
}

function Source({ view }: { view: ConflictInspection }) {
  const t = useT();
  const { groups, blobs, records, format, mode, heads } = view.indexScope.conflicts;
  return <>
    <div className="select-text space-y-1 break-all" data-testid="fleet-conflict-source">
      <p>{view.taskId} · {view.worktreeId} · {view.dispatchId}</p>
      <p>{t("orchestration.recoveryRepo")} · <bdi>{view.repoRoot}</bdi></p>
      <p>{t("orchestration.recoveryCheckout")} · <bdi>{view.checkout}</bdi></p>
      <p>{t("orchestration.recoveryBranch")} · <bdi>{view.branch}</bdi> · <span className="font-mono">{view.head}</span></p>
      <p>{t("orchestration.recoveryIntent", { date: date(view.startedAtMs) })}</p>
      <p>{t(view.gitLocked ? "orchestration.retainedLocked" : "orchestration.retainedUnlocked")}</p>
    </div>
    <div data-testid="fleet-conflict-origin" className="space-y-1">
      <p className="font-semibold">{t("orchestration.conflictScope", { format, records, groups, blobs })}</p>
      <p>{t(modeNames[mode])}</p>
      {heads !== undefined && <p data-testid="fleet-conflict-heads" className="font-medium">
        {t("orchestration.conflictHeadCount", { count: heads })}
      </p>}
      <p>{t("orchestration.conflictOrigin", { date: date(view.checkpointAtMs) })}</p>
    </div>
  </>;
}

export function FleetConflictStages(props: CheckoutReviewProps) {
  const t = useT();
  const owner = props.subscription;
  const { target, disabled, page, selected, busy, notice, inspection, measured, protection, accepted, opener, cancel,
    expired, choice, act, choose, setAccepted } =
    useCheckoutReview<ConflictInspection, ConflictReport, never, Protected>(props, {
      capability: "worktree.retainedConflicts",
      inspect: (target, row) => inspectConflicts(target, row, owner),
      compare: (target, view) => compareConflicts(target, view, owner),
      dismiss: (target, review) => dismissConflicts(target, review, owner),
    });

  return <>
    <Button ref={opener} data-testid="fleet-conflict-open" disabled={!!busy || disabled || !!page} busy={busy === "open"}
      onClick={() => void act("open")}>{t("orchestration.conflictOpen")}</Button>
    {notice && <p role="alert" data-testid="fleet-conflict-error">{t("orchestration.conflictStale")}</p>}
    {page && <Modal testId="fleet-conflict-dialog" title={t("orchestration.conflictTitle")} size="wide"
      initialFocus='[data-testid="fleet-conflict-dialog-cancel"]' returnFocus={opener.current}
      onCancel={() => void act("cancel")} footer={<div className="flex flex-wrap justify-end gap-2">
        <Button data-testid="fleet-conflict-dialog-cancel" ref={cancel} disabled={busy === "back" || busy === "cancel"}
          busy={busy === "cancel"} onClick={() => void act("cancel")}>
          {t(measured ? "orchestration.conflictClose" : "orchestration.recoveryCancel")}
        </Button>
        {inspection ? <>
          <Button data-testid="fleet-conflict-back" disabled={!!busy} busy={busy === "back"}
            onClick={() => void act("back")}>{t("orchestration.retainedBack")}</Button>
          {!measured && <Button data-testid="fleet-conflict-dialog-confirm" variant="primary" busy={busy === "compare"}
            disabled={!accepted || expired || !!busy} onClick={() => void act("compare")}>
            {t("orchestration.stagingCompare")}
          </Button>}
        </> : <>
          {page.more && <Button data-testid="fleet-conflict-next" busy={busy === "next"} disabled={!!busy}
            onClick={() => void act("next")}>{t("orchestration.recoveryNext")}</Button>}
          <Button data-testid="fleet-conflict-inspect" variant="primary" disabled={!choice || !!busy} busy={busy === "inspect"}
            onClick={() => void act("inspect")}>{t("orchestration.stagingInspect")}</Button>
        </>}
      </div>}>
      <div className="space-y-3 break-words text-xs">
        <p>{t("orchestration.conflictPurpose", { run: target.runId })}</p>
        {!page.items.length && <p role="status">{t("orchestration.recoveryEmpty")}</p>}
        {!inspection && !!page.items.length && <label className="block">
          {t("orchestration.recoveryChoice")}
          <select data-testid="fleet-conflict-choice" className="taomni-input w-full" value={selected}
            disabled={!!busy} onChange={(e) => choose(e.target.value)}>
            <option value="">{t("orchestration.recoveryChoose")}</option>
            {page.items.map((item) => <option key={item.worktreeId} value={item.worktreeId}>
              {item.taskId} · {item.worktreeId}
            </option>)}
          </select>
        </label>}
        {protection && <p role="status" data-testid="fleet-conflict-block" className="text-[var(--taomni-warning-text)]">
          {t(warning[protection.reason])}
        </p>}
        {expired && <p role="alert" data-testid="fleet-conflict-expired">{t("orchestration.recoveryExpired")}</p>}
        {inspection && !expired && <>
          <Source view={inspection} />
          {measured ? <Summary key={measured.inspection} report={measured} disabled={!!busy} /> : <>
            <p data-testid="fleet-conflict-limits">{t("orchestration.conflictLimit")}</p>
            <label className="flex min-h-6 items-start gap-2">
              <input type="checkbox" className="taomni-checkbox" data-testid="fleet-conflict-consent"
                disabled={!!busy} checked={accepted} onChange={(event) => setAccepted(event.target.checked)} />
              {t("orchestration.conflictAllow")}
            </label>
          </>}
        </>}
      </div>
    </Modal>}
  </>;
}
