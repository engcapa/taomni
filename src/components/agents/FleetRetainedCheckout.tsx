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

function date(ms: number) {
  return new Date(ms).toLocaleString(getLocale());
}

export function FleetRetainedCheckout({ recordLinks, ...props }: CheckoutReviewProps & { recordLinks?: boolean }) {
  const t = useT();
  const { target, disabled, page, selected, busy, notice, inspection, measured, protection, accepted, opener, cancel,
    expired, choice, prompt, confirming, act, choose, setAccepted } =
    useCheckoutReview<Inspection, Measurement, Receipt, Protected>(props, {
      capability: "worktree.retained", inspect: inspectRetained, compare: compareRetained,
      keep: keepRetained, dismiss: dismissRetained,
    });

  return <>
    <Button ref={opener} data-testid="fleet-retained-open" busy={busy === "open"} disabled={disabled || !!page || !!busy}
      onClick={() => void act("open")}>{t("orchestration.retainedOpen")}</Button>
    {notice && (typeof notice === "string"
      ? <p role="alert" data-testid="fleet-retained-error">{t(notice === "uncertain" ? "orchestration.retainedUncertain" : "orchestration.retainedChanged")}</p>
      : <p role="status" data-testid="fleet-retained-receipt">
        {t("orchestration.retainedKept", { task: notice.taskId, id: notice.worktreeId, date: date(notice.recordedAtMs) })}
      </p>)}
    {page && <Modal testId="fleet-retained-modal" title={t("orchestration.retainedTitle")}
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
              {t("orchestration.retainedKeep")}
            </Button> :
            <Button variant="primary" data-testid="fleet-retained-compare" busy={busy === "compare"}
              disabled={!!busy || expired || !accepted} onClick={() => void act("compare")}>
              {t("orchestration.retainedCompare")}
            </Button>)}
        </> : <>
          {page.more && <Button data-testid="fleet-retained-next" busy={busy === "next"} disabled={!!busy}
            onClick={() => void act("next")}>{t("orchestration.recoveryNext")}</Button>}
          <Button data-testid="fleet-retained-inspect" busy={busy === "inspect"} disabled={!choice || !!busy}
            onClick={() => void act("inspect")}>{t("orchestration.retainedInspect")}</Button>
        </>}
      </div>}>
      <div className="space-y-3 break-words text-xs">
        <p>{t("orchestration.retainedScope", { run: target.runId })}</p>
        {!page.items.length && <p role="status">{t("orchestration.recoveryEmpty")}</p>}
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
            <p>{t(inspection.gitLocked ? "orchestration.retainedLocked" : "orchestration.retainedUnlocked")}</p>
            <p>{inspection.previousAtMs === null ? t("orchestration.retainedNew")
              : t("orchestration.retainedPrevious", { date: date(inspection.previousAtMs) })}</p>
          </div>
          {measured ? <div role="status" data-testid="fleet-retained-outcome" className="space-y-1">
            <p>{t("orchestration.retainedCounts", { files: String(measured.files), bytes: String(measured.bytes) })}</p>
            <p>{t(resultKeys[measured.status])}</p>
          </div> : <p>{t("orchestration.retainedReadScope")}</p>}
          {expired && <p role="alert" data-testid="fleet-retained-expired">{t("orchestration.recoveryExpired")}</p>}
          {confirming && recordLinks && <p data-testid="fleet-retained-link-evidence">{t("orchestration.unregisteredBaseline")}</p>}
          {prompt && <label key={confirming ? "keep" : "read"} className="flex items-start gap-2">
            <input type="checkbox" className="taomni-checkbox" data-testid="fleet-retained-confirm"
              disabled={expired || !!busy} checked={accepted && !expired} onChange={(e) => setAccepted(e.target.checked)} />
            {t(confirming ? "orchestration.retainedKeepConsent" : "orchestration.retainedReadConsent")}
          </label>}
        </>}
      </div>
    </Modal>}
  </>;
}
