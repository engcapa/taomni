import { getLocale, useT } from "../../lib/i18n";
import {
  verifyUnregistered, dismissUnregistered, inspectUnregistered, recordUnregistered,
  type Inspection, type Verification, type Protected, type Receipt,
} from "../../lib/orchestration/unregisteredCheckout";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";
import { useCheckoutReview, type CheckoutReviewProps } from "./useCheckoutReview";

const reasonKeys = {
  noBaseline: "orchestration.unregisteredNoBaseline",
  filesChanged: "orchestration.unregisteredFilesChanged",
  noOrigin: "orchestration.retainedReasonNoOrigin",
  detached: "orchestration.retainedReasonDetached",
  otherReceipt: "orchestration.unregisteredOtherReceipt",
  notQuarantined: "orchestration.retainedReasonNotQuarantined",
  dependency: "orchestration.retainedReasonDependency",
  unverified: "orchestration.retainedReasonUnverified",
  offline: "orchestration.retainedReasonOffline",
  missing: "orchestration.unregisteredReasonMissing",
  partial: "orchestration.unregisteredReasonPartial",
  identity: "orchestration.registrationReasonIdentity",
  busy: "orchestration.retainedReasonBusy",
  linkage: "orchestration.registrationReasonLinkage",
  unsupported: "orchestration.retainedReasonUnsupported",
  conflict: "orchestration.registrationReasonConflict",
  unsafeEntry: "orchestration.unregisteredReasonUnsafeEntry",
  limit: "orchestration.unregisteredReasonLimit",
} as const satisfies Record<Protected["reason"], string>;

const resultKeys = {
  unregisteredReady: "orchestration.unregisteredReady",
  unregisteredSame: "orchestration.unregisteredSame",
  unregisteredChanged: "orchestration.unregisteredChanged",
} as const satisfies Record<Verification["status"], string>;

function date(ms: number) {
  return new Date(ms).toLocaleString(getLocale());
}

export function FleetUnregistered(props: CheckoutReviewProps) {
  const t = useT();
  const { target, disabled, page, selected, busy, notice, inspection, measured, protection, accepted, opener, cancel,
    expired, choice, prompt, confirming, act, choose, setAccepted } =
    useCheckoutReview<Inspection, Verification, Receipt, Protected>(props, {
      capability: "worktree.unregistered", inspect: inspectUnregistered, compare: verifyUnregistered,
      keep: recordUnregistered, dismiss: dismissUnregistered,
    });

  return <>
    <Button ref={opener} data-testid="fleet-unregistered-open" busy={busy === "open"} disabled={disabled || !!page || !!busy}
      onClick={() => void act("open")}>{t("orchestration.unregisteredOpen")}</Button>
    {notice && (typeof notice === "string"
      ? <p role="alert" data-testid="fleet-unregistered-error">{t(notice === "uncertain" ? "orchestration.registrationUncertain" : "orchestration.retainedChanged")}</p>
      : <p role="status" data-testid="fleet-unregistered-receipt">
        {t("orchestration.unregisteredRecorded", { task: notice.taskId, id: notice.worktreeId, date: date(notice.recordedAtMs) })}
      </p>)}
    {page && <Modal testId="fleet-unregistered-modal" title={t("orchestration.unregisteredTitle")}
      initialFocus='[data-testid="fleet-unregistered-cancel"]' closeLabel={t("orchestration.settingsClose")}
      onCancel={() => void act("cancel")}
      footer={<div className="flex flex-wrap gap-2">
        <Button ref={cancel} data-testid="fleet-unregistered-cancel" busy={busy === "cancel"}
          disabled={busy === "cancel" || busy === "back"} onClick={() => void act("cancel")}>
          {t("orchestration.recoveryCancel")}
        </Button>
        {inspection ? <>
          <Button data-testid="fleet-unregistered-back" busy={busy === "back"} disabled={!!busy}
            onClick={() => void act("back")}>{t("orchestration.retainedBack")}</Button>
          {prompt && (confirming ?
            <Button variant="primary" data-testid="fleet-unregistered-record" busy={busy === "keep"}
              disabled={!!busy || expired || !accepted} onClick={() => void act("keep")}>
              {t("orchestration.registrationRecord")}
            </Button> :
            <Button variant="primary" data-testid="fleet-unregistered-verify" busy={busy === "compare"}
              disabled={!!busy || expired || !accepted} onClick={() => void act("compare")}>
              {t("orchestration.unregisteredVerify")}
            </Button>)}
        </> : <>
          {page.more && <Button data-testid="fleet-unregistered-next" busy={busy === "next"} disabled={!!busy}
            onClick={() => void act("next")}>{t("orchestration.recoveryNext")}</Button>}
          <Button data-testid="fleet-unregistered-inspect" busy={busy === "inspect"} disabled={!choice || !!busy}
            onClick={() => void act("inspect")}>{t("orchestration.unregisteredInspect")}</Button>
        </>}
      </div>}>
      <div className="space-y-3 break-words text-xs">
        <p>{t("orchestration.unregisteredScope", { run: target.runId })}</p>
        {!page.items.length && <p role="status">{t("orchestration.recoveryEmpty")}</p>}
        {!inspection && !!page.items.length && <label className="block">
          {t("orchestration.recoveryChoice")}
          <select data-testid="fleet-unregistered-choice" className="taomni-input w-full" value={selected} disabled={!!busy}
            onChange={(e) => choose(e.target.value)}>
            <option value="">{t("orchestration.recoveryChoose")}</option>
            {page.items.map((item) => <option key={item.worktreeId} value={item.worktreeId}>
              {item.taskId} · {item.worktreeId}
            </option>)}
          </select>
        </label>}
        {protection && <p role="status" data-testid="fleet-unregistered-block" className="text-[var(--taomni-warning-text)]">
          {t(reasonKeys[protection.reason])}
          {protection.previousAtMs !== null && <> {t("orchestration.registrationPriorHold", {
            date: date(protection.previousAtMs),
          })}</>}
        </p>}
        {inspection && <>
          <div data-testid="fleet-unregistered-evidence" className="select-text space-y-1 break-all">
            <p>{inspection.taskId} · {inspection.worktreeId} · {inspection.dispatchId}</p>
            <p>{t("orchestration.recoveryIntent", { date: date(inspection.startedAtMs) })}</p>
            <p>{t("orchestration.unregisteredPrior", { date: date(inspection.retainedAtMs),
              files: inspection.files, bytes: inspection.bytes })}</p>
            <p>{t(inspection.lockedAtBaseline ? "orchestration.unregisteredFormerLock" : "orchestration.unregisteredFormerNoLock")}</p>
            <p>{t(inspection.directoryPresent ? "orchestration.unregisteredDirectory" : "orchestration.unregisteredNoDirectory")}</p>
            {inspection.previousAtMs !== null && <p>{t("orchestration.unregisteredPrevious", { date: date(inspection.previousAtMs) })}</p>}
          </div>
          {measured ? <div role="status" data-testid="fleet-unregistered-outcome" className="space-y-1">
            <p>{t("orchestration.unregisteredAbsence")}</p>
            <p>{t(resultKeys[measured.status])}</p>
          </div> : <p>{t("orchestration.unregisteredVerifyScope")}</p>}
          {expired && <p role="alert" data-testid="fleet-unregistered-expired">{t("orchestration.recoveryExpired")}</p>}
          {prompt && <label key={confirming ? "keep" : "read"} className="flex items-start gap-2">
            <input type="checkbox" className="taomni-checkbox" data-testid="fleet-unregistered-confirm"
              disabled={expired || !!busy} checked={accepted && !expired} onChange={(e) => setAccepted(e.target.checked)} />
            {t(confirming ? "orchestration.unregisteredRecordConsent" : "orchestration.unregisteredVerifyConsent")}
          </label>}
        </>}
      </div>
    </Modal>}
  </>;
}
