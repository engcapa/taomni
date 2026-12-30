import { useState } from "react";
import { getLocale, useT } from "../../lib/i18n";
import {
  compareRetained, dismissRetained, inspectRetained, keepRetained,
  type Inspection, type Measurement, type Protected, type Receipt,
} from "../../lib/orchestration/retainedCheckout";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";
import { useCheckoutReview, type CheckoutReviewProps } from "./useCheckoutReview";

const reasonKeys = {
  noOrigin: "orchestration.retainedReasonNoOrigin",
  detached: "orchestration.retainedReasonDetached",
  otherReceipt: "orchestration.retainedReasonOtherReceipt",
  notQuarantined: "orchestration.retainedReasonNotQuarantined",
  dependency: "orchestration.retainedReasonDependency",
  unverified: "orchestration.retainedReasonUnverified",
  offline: "orchestration.retainedReasonOffline",
  missing: "orchestration.retainedReasonMissing",
  baselineMissing: "orchestration.retainedReasonBaselineMissing",
  partial: "orchestration.retainedReasonPartial",
  identity: "orchestration.retainedReasonIdentity",
  busy: "orchestration.retainedReasonBusy",
  linkage: "orchestration.retainedReasonLinkage",
  unsupported: "orchestration.retainedReasonUnsupported",
  conflict: "orchestration.retainedReasonConflict",
  unsafeEntry: "orchestration.retainedReasonUnsafeEntry",
  limit: "orchestration.retainedReasonLimit",
} as const satisfies Record<Protected["reason"], string>;

const resultKeys = {
  matched: "orchestration.retainedResultMatched",
  same: "orchestration.retainedResultSame",
  different: "orchestration.retainedResultDifferent",
  attributesChanged: "orchestration.retainedResultAttributesChanged",
  lockChanged: "orchestration.retainedResultLockChanged",
} as const satisfies Record<Measurement["status"], string>;

const treeResultKeys = {
  matched: "orchestration.retainedTreeMatched",
  same: "orchestration.retainedTreeSame",
  different: "orchestration.retainedTreeDifferent",
  attributesChanged: "orchestration.retainedResultAttributesChanged",
  lockChanged: "orchestration.retainedResultLockChanged",
} as const satisfies Record<Measurement["status"], string>;

function date(ms: number) {
  return new Date(ms).toLocaleString(getLocale());
}

interface Props extends CheckoutReviewProps {
  recordLinks?: boolean;
  allowTree?: boolean;
}

export function FleetRetainedCheckout({ recordLinks, allowTree, ...props }: Props) {
  const [tree, setTree] = useState(false);
  const t = useT();
  const { target, disabled, page, selected, busy, notice, inspection, measured, protection, accepted, opener, cancel,
    expired, choice, prompt, confirming, act, choose, setAccepted } =
    useCheckoutReview<Inspection, Measurement, Receipt, Protected>(props, {
      capability: tree ? "worktree.retainedTree" : "worktree.retained",
      inspect: (owner, item) => inspectRetained(owner, item, tree),
      compare: (owner, view) => compareRetained(owner, view, tree),
      keep: (owner, view, data) => keepRetained(owner, view, data, tree),
      dismiss: (owner, review) => dismissRetained(owner, review, tree),
    });

  return <>
    <Button ref={opener} data-testid="fleet-retained-open" busy={busy === "open"} disabled={disabled || !!page || !!busy}
      onClick={() => void act("open")}>{t("orchestration.retainedOpen")}</Button>
    {notice && (typeof notice === "string"
      ? <p role="alert" data-testid="fleet-retained-error">{t(notice === "uncertain" ? "orchestration.retainedUncertain" : "orchestration.retainedChanged")}</p>
      : <p role="status" data-testid="fleet-retained-receipt">
        {t(notice.checkpointAtMs ? "orchestration.retainedTreeKept" : "orchestration.retainedKept", { task: notice.taskId, id: notice.worktreeId, date: date(notice.recordedAtMs) })}
      </p>)}
    {page && <Modal testId="fleet-retained-modal" title={t(tree ? "orchestration.retainedTreeTitle" : "orchestration.retainedTitle")}
      initialFocus='[data-testid="fleet-retained-cancel"]' closeLabel={t("orchestration.settingsClose")}
      onCancel={() => void act("cancel")}
      footer={<div className="flex flex-wrap gap-2">
        <Button ref={cancel} data-testid="fleet-retained-cancel" busy={busy === "cancel"}
          disabled={busy === "cancel" || busy === "back"} onClick={() => void act("cancel")}>
          {t("orchestration.recoveryCancel")}
        </Button>
        {inspection ? <>
          <Button data-testid="fleet-retained-back" busy={busy === "back"} disabled={!!busy}
            onClick={() => void act("back")}>{t("orchestration.retainedBack")}</Button>
          {prompt && (confirming ?
            <Button variant="primary" data-testid="fleet-retained-keep" busy={busy === "keep"}
              disabled={!!busy || expired || !accepted} onClick={() => void act("keep")}>
              {t(tree ? "orchestration.retainedTreeSave" : "orchestration.retainedKeep")}
            </Button> :
            <Button variant="primary" data-testid="fleet-retained-compare" busy={busy === "compare"}
              disabled={!!busy || expired || !accepted} onClick={() => void act("compare")}>
              {t(tree ? "orchestration.retainedTreeCompare" : "orchestration.retainedCompare")}
            </Button>)}
        </> : <>
          {page.more && <Button data-testid="fleet-retained-next" busy={busy === "next"} disabled={!!busy}
            onClick={() => void act("next")}>{t("orchestration.recoveryNext")}</Button>}
          <Button data-testid="fleet-retained-inspect" busy={busy === "inspect"} disabled={!choice || !!busy}
            onClick={() => void act("inspect")}>{t(tree ? "orchestration.retainedTreeInspect" : "orchestration.retainedInspect")}</Button>
        </>}
      </div>}>
      <div className="space-y-3 break-words text-xs">
        <p>{t("orchestration.retainedScope", { run: target.runId })}</p>
        {!page.items.length && <p role="status">{t("orchestration.recoveryEmpty")}</p>}
        {allowTree && !inspection && !!page.items.length && <div className="space-y-1">
          <label className="flex items-start gap-2">
            <input type="checkbox" className="taomni-checkbox" checked={tree} disabled={!!busy}
              data-testid="fleet-retained-tree" onChange={(event) => {
                choose("");
                setAccepted(false);
                setTree(event.target.checked);
              }} />
            {t("orchestration.retainedTreeChoice")}
          </label>
          {tree && <p data-testid="fleet-retained-tree-scope">{t("orchestration.retainedTreeScope")}</p>}
        </div>}
        {!inspection && !!page.items.length && <label className="block">
          {t("orchestration.recoveryChoice")}
          <select data-testid="fleet-retained-choice" className="taomni-input w-full" value={selected} disabled={!!busy}
            onChange={(e) => choose(e.target.value)}>
            <option value="">{t("orchestration.recoveryChoose")}</option>
            {page.items.map((item) => <option key={item.worktreeId} value={item.worktreeId}>
              {item.taskId} · {item.worktreeId}
            </option>)}
          </select>
        </label>}
        {protection && <p role="status" data-testid="fleet-retained-block" className="text-[var(--taomni-warning-text)]">
          {t(reasonKeys[protection.reason])}
        </p>}
        {inspection && <>
          <div data-testid="fleet-retained-evidence" className="select-text space-y-1 break-all">
            <p>{inspection.taskId} · {inspection.worktreeId} · {inspection.dispatchId}</p>
            <p>{t("orchestration.recoveryRepo")} · <bdi>{inspection.repoRoot}</bdi></p>
            <p>{t("orchestration.recoveryCheckout")} · <bdi>{inspection.checkout}</bdi></p>
            <p>{t("orchestration.recoveryBranch")} · <bdi>{inspection.branch}</bdi> · <span className="font-mono">{inspection.head}</span></p>
            <p>{t("orchestration.recoveryIntent", { date: date(inspection.startedAtMs) })}</p>
            {tree && inspection.checkpointAtMs && <p data-testid="fleet-retained-tree-date">
              {t("orchestration.retainedTreeDate", { date: date(inspection.checkpointAtMs) })}
            </p>}
            <p>{t(inspection.gitLocked ? "orchestration.retainedLocked" : "orchestration.retainedUnlocked")}</p>
            <p>{inspection.previousAtMs === null ? t("orchestration.retainedNew")
              : t("orchestration.retainedPrevious", { date: date(inspection.previousAtMs) })}</p>
          </div>
          {measured ? <div role="status" data-testid="fleet-retained-outcome" className="space-y-1">
            <p>{t("orchestration.retainedCounts", { files: String(measured.files), bytes: String(measured.bytes) })}</p>
            <p>{t((tree ? treeResultKeys : resultKeys)[measured.status])}</p>
            {!!measured.omittedDirectories && <p data-testid="fleet-retained-tree-empty">
              {t("orchestration.retainedTreeEmpty", { count: String(measured.omittedDirectories) })}
            </p>}
          </div> : <p>{t(tree ? "orchestration.retainedTreeRead" : "orchestration.retainedReadScope")}</p>}
          {expired && <p role="alert" data-testid="fleet-retained-expired">{t("orchestration.recoveryExpired")}</p>}
          {confirming && !tree && recordLinks && <p data-testid="fleet-retained-link-evidence">{t("orchestration.unregisteredBaseline")}</p>}
          {prompt && <label key={confirming ? "keep" : "read"} className="flex items-start gap-2">
            <input type="checkbox" className="taomni-checkbox" data-testid="fleet-retained-confirm"
              disabled={expired || !!busy} checked={accepted && !expired} onChange={(e) => setAccepted(e.target.checked)} />
            {tree ? t(confirming ? "orchestration.retainedTreeKeepConsent" : "orchestration.retainedTreeReadConsent")
              : t(confirming ? "orchestration.retainedKeepConsent" : "orchestration.retainedReadConsent")}
          </label>}
        </>}
      </div>
    </Modal>}
  </>;
}
