import { getLocale, useT } from "../../lib/i18n";
import {
  verifyRegistration, dismissRegistration, inspectRegistration, recordRegistration,
  type Inspection, type Verification, type Protected, type Receipt,
} from "../../lib/orchestration/registration";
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
  missing: "orchestration.registrationReasonMissing",
  partial: "orchestration.registrationReasonPartial",
  identity: "orchestration.registrationReasonIdentity",
  busy: "orchestration.retainedReasonBusy",
  linkage: "orchestration.registrationReasonLinkage",
  unsupported: "orchestration.retainedReasonUnsupported",
  conflict: "orchestration.registrationReasonConflict",
  unsafeEntry: "orchestration.registrationReasonUnsafeEntry",
  limit: "orchestration.registrationReasonLimit",
} as const satisfies Record<Protected["reason"], string>;

const resultKeys = {
  registrationReady: "orchestration.registrationReady",
  registrationSame: "orchestration.registrationSame",
  registrationChanged: "orchestration.registrationChanged",
} as const satisfies Record<Verification["status"], string>;

function date(ms: number) {
  return new Date(ms).toLocaleString(getLocale());
}

export function FleetRegistration(props: CheckoutReviewProps) {
  const t = useT();
  const { target, disabled, page, selected, busy, notice, inspection, measured, protection, accepted, opener, cancel,
    expired, choice, prompt, confirming, act, choose, setAccepted } =
    useCheckoutReview<Inspection, Verification, Receipt, Protected>(props, {
      capability: "worktree.registration", inspect: inspectRegistration, compare: verifyRegistration,
      keep: recordRegistration, dismiss: dismissRegistration,
    });

  return <>
    <Button ref={opener} data-testid="fleet-registration-open" busy={busy === "open"} disabled={disabled || !!page || !!busy}
      onClick={() => void act("open")}>{t("orchestration.registrationOpen")}</Button>
    {notice && (typeof notice === "string"
      ? <p role="alert" data-testid="fleet-registration-error">{t(notice === "uncertain" ? "orchestration.registrationUncertain" : "orchestration.retainedChanged")}</p>
      : <p role="status" data-testid="fleet-registration-receipt">
        {t("orchestration.registrationRecorded", { task: notice.taskId, id: notice.worktreeId, date: date(notice.recordedAtMs) })}
      </p>)}
    {page && <Modal testId="fleet-registration-modal" title={t("orchestration.registrationTitle")}
      initialFocus='[data-testid="fleet-registration-cancel"]' closeLabel={t("orchestration.settingsClose")}
      onCancel={() => void act("cancel")}
      footer={<div className="flex flex-wrap gap-2">
        <Button ref={cancel} data-testid="fleet-registration-cancel" busy={busy === "cancel"}
          disabled={busy === "cancel" || busy === "back"} onClick={() => void act("cancel")}>
          {t("orchestration.recoveryCancel")}
        </Button>
        {inspection ? <>
          <Button data-testid="fleet-registration-back" busy={busy === "back"} disabled={!!busy}
            onClick={() => void act("back")}>{t("orchestration.retainedBack")}</Button>
          {prompt && (confirming ?
            <Button variant="primary" data-testid="fleet-registration-record" busy={busy === "keep"}
              disabled={!!busy || expired || !accepted} onClick={() => void act("keep")}>
              {t("orchestration.registrationRecord")}
            </Button> :
            <Button variant="primary" data-testid="fleet-registration-verify" busy={busy === "compare"}
              disabled={!!busy || expired || !accepted} onClick={() => void act("compare")}>
              {t("orchestration.registrationVerify")}
            </Button>)}
        </> : <>
          {page.more && <Button data-testid="fleet-registration-next" busy={busy === "next"} disabled={!!busy}
            onClick={() => void act("next")}>{t("orchestration.recoveryNext")}</Button>}
          <Button data-testid="fleet-registration-inspect" busy={busy === "inspect"} disabled={!choice || !!busy}
            onClick={() => void act("inspect")}>{t("orchestration.registrationInspect")}</Button>
        </>}
      </div>}>
      <div className="space-y-3 break-words text-xs">
        <p>{t("orchestration.registrationScope", { run: target.runId })}</p>
        {!page.items.length && <p role="status">{t("orchestration.recoveryEmpty")}</p>}
        {!inspection && !!page.items.length && <label className="block">
          {t("orchestration.recoveryChoice")}
          <select data-testid="fleet-registration-choice" className="taomni-input w-full" value={selected} disabled={!!busy}
            onChange={(e) => choose(e.target.value)}>
            <option value="">{t("orchestration.recoveryChoose")}</option>
            {page.items.map((item) => <option key={item.worktreeId} value={item.worktreeId}>
              {item.taskId} · {item.worktreeId}
            </option>)}
          </select>
        </label>}
        {protection && <p role="status" data-testid="fleet-registration-block" className="text-[var(--taomni-warning-text)]">
          {t(reasonKeys[protection.reason])}
          {protection.previousAtMs !== null && <> {t("orchestration.registrationPriorHold", {
            date: date(protection.previousAtMs),
          })}</>}
        </p>}
        {inspection && <>
          <div data-testid="fleet-registration-evidence" className="select-text space-y-1 break-all">
            <p>{inspection.taskId} · {inspection.worktreeId} · {inspection.dispatchId}</p>
            <p>{t("orchestration.recoveryRepo")} · <bdi>{inspection.repoRoot}</bdi></p>
            <p>{t("orchestration.recoveryCheckout")} · <bdi>{inspection.checkout}</bdi></p>
            <p>{t("orchestration.recoveryBranch")} · <bdi>{inspection.branch}</bdi> · <span className="font-mono">{inspection.head}</span></p>
            <p>{t("orchestration.recoveryIntent", { date: date(inspection.startedAtMs) })}</p>
            <p>{t(inspection.gitLocked ? "orchestration.registrationLocked" : "orchestration.registrationUnlocked")}</p>
            {inspection.retainedAtMs !== null && <p>
              {t("orchestration.registrationRetained", { date: date(inspection.retainedAtMs) })}
            </p>}
            <p>{inspection.previousAtMs === null ? t("orchestration.registrationNew")
              : t("orchestration.registrationPrevious", { date: date(inspection.previousAtMs) })}</p>
          </div>
          {measured ? <div role="status" data-testid="fleet-registration-outcome" className="space-y-1">
            <p>{t("orchestration.registrationAbsence")}</p>
            <p>{t(resultKeys[measured.status])}</p>
          </div> : <p>{t("orchestration.registrationVerifyScope")}</p>}
          {expired && <p role="alert" data-testid="fleet-registration-expired">{t("orchestration.recoveryExpired")}</p>}
          {prompt && <label key={confirming ? "keep" : "read"} className="flex items-start gap-2">
            <input type="checkbox" className="taomni-checkbox" data-testid="fleet-registration-confirm"
              disabled={expired || !!busy} checked={accepted && !expired} onChange={(e) => setAccepted(e.target.checked)} />
            {t(confirming ? "orchestration.registrationRecordConsent" : "orchestration.registrationVerifyConsent")}
          </label>}
        </>}
      </div>
    </Modal>}
  </>;
}
