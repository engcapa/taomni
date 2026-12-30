import { getLocale, useT } from "../../lib/i18n";
import {
  compareExtended, dismissExtended, inspectExtended, keepExtended, type Category,
  type ExtendedInspection, type ExtendedReceipt, type ExtendedReport,
} from "../../lib/orchestration/extendedIndex";
import type { Protected } from "../../lib/orchestration/retainedCheckout";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";
import { reasonKeys } from "./retainedReasons";
import { useCheckoutReview, type CheckoutReviewProps } from "./useCheckoutReview";

const originalKeys = {
  unavailable: "orchestration.stagingLegacy",
  exact: "orchestration.stagingExact",
  metadata: "orchestration.stagingMetadata",
  changed: "orchestration.stagingChanged",
} as const satisfies Record<ExtendedReport["staging"]["original"], string>;

function date(ms: number) {
  return new Date(ms).toLocaleString(getLocale());
}

function Detail({ counts }: { counts: Category }) {
  const t = useT();
  return <ul className="list-disc space-y-1 ps-5">
    <li>{t("orchestration.stagingSame", { count: counts.unchanged })}</li>
    <li>{t("orchestration.stagingContent", { count: counts.contentOnly })}</li>
    <li>{t("orchestration.stagingMode", { count: counts.modeOnly })}</li>
    <li>{t("orchestration.stagingBoth", { count: counts.contentAndMode })}</li>
    <li>{t("orchestration.stagingIndexOnly", { count: counts.indexOnly })}</li>
  </ul>;
}

function Report({ report }: { report: ExtendedReport }) {
  const t = useT();
  const { staging, files, bytes, omittedDirectories } = report;
  const { ordinary, skipped, intentPresent, intentMissing, diskOnly } = staging.coverage;
  const noCopy = [ordinary, skipped].reduce((total, row) => total + row.contentOnly + row.contentAndMode + row.indexOnly, 0);
  return <div role="status" data-testid="fleet-index-v3-report" className="space-y-3">
    <p>{t("orchestration.stagingTotals", { time: date(report.comparedAtMs), entries: staging.staged, files, bytes })}</p>
    <p data-testid="fleet-index-v3-original">{t(originalKeys[staging.original])}</p>
    <p>{t(staging.knownEntriesMatchPublished ? "orchestration.indexFlagsMatch" : "orchestration.indexFlagsDiffer")}</p>
    <p>{t(staging.diskMatchesPublished ? "orchestration.stagingDiskMatches" : "orchestration.stagingDiskDiffers")}</p>
    {omittedDirectories > 0 && <p>{t("orchestration.stagingOmitted", { count: omittedDirectories })}</p>}
    <section data-testid="fleet-index-v3-ordinary">
      <h4 className="font-semibold">{t("orchestration.indexFlagsOrdinary")}</h4>
      <Detail counts={ordinary} />
    </section>
    <section data-testid="fleet-index-v3-skipped">
      <h4 className="font-semibold">{t("orchestration.indexFlagsSkipped")}</h4>
      <p>{t("orchestration.indexFlagsSkipRisk")}</p>
      <Detail counts={skipped} />
    </section>
    <div data-testid="fleet-index-v3-uncovered" className="space-y-1">
      <p>{t("orchestration.indexFlagsIntent", { present: intentPresent, missing: intentMissing })}</p>
      <p>{t("orchestration.indexFlagsPlaceholder")}</p>
      <p>{t("orchestration.stagingDiskOnly", { count: diskOnly })}</p>
      <p>{t("orchestration.indexFlagsNoCopy", { count: noCopy })}</p>
    </div>
    <p className="text-[var(--taomni-warning-text)]">{t("orchestration.stagingNext")}</p>
    {!report.review && <p data-testid="fleet-index-v3-history">{t(report.observation === "same" ? "orchestration.indexFlagsSame"
      : report.observation === "changed" ? "orchestration.indexFlagsChanged" : "orchestration.indexFlagsNoSave")}</p>}
  </div>;
}

export function FleetExtendedIndex(props: CheckoutReviewProps) {
  const t = useT();
  const owner = props.subscription;
  const { target, disabled, page, selected, busy, notice, inspection, measured, protection, accepted, opener, cancel,
    expired, choice, prompt, confirming, act, choose, setAccepted } =
    useCheckoutReview<ExtendedInspection, ExtendedReport, ExtendedReceipt, Protected>(props, {
      capability: "worktree.retainedIndexV3",
      inspect: (target, row) => inspectExtended(target, row, owner),
      compare: (target, view) => compareExtended(target, view, owner),
      keep: (target, view, data) => keepExtended(target, view, data, owner),
      dismiss: (target, review) => dismissExtended(target, review, owner),
    });

  return <>
    <Button ref={opener} data-testid="fleet-index-v3-open" busy={busy === "open"} disabled={!!busy || disabled || !!page}
      onClick={() => void act("open")}>{t("orchestration.indexFlagsOpen")}</Button>
    {notice && (typeof notice === "string"
      ? <p role="alert" data-testid="fleet-index-v3-error">
        {t(notice === "uncertain" ? "orchestration.indexFlagsUnknown" : "orchestration.stagingInvalid")}
      </p>
      : <p role="status" data-testid="fleet-index-v3-receipt">
        {t("orchestration.indexFlagsKept", { task: notice.taskId, date: date(notice.recordedAtMs) })}
      </p>)}
    {page && <Modal testId="fleet-index-v3-modal" title={t("orchestration.indexFlagsTitle")}
      initialFocus='[data-testid="fleet-index-v3-cancel"]' closeLabel={t("orchestration.settingsClose")}
      onCancel={() => void act("cancel")}
      footer={<div className="flex flex-wrap gap-2">
        <Button ref={cancel} data-testid="fleet-index-v3-cancel" disabled={busy === "cancel" || busy === "back"}
          busy={busy === "cancel"} onClick={() => void act("cancel")}>{t("orchestration.recoveryCancel")}</Button>
        {inspection ? <>
          <Button data-testid="fleet-index-v3-back" disabled={!!busy} busy={busy === "back"}
            onClick={() => void act("back")}>{t("orchestration.retainedBack")}</Button>
          {!measured && <Button data-testid="fleet-index-v3-compare" variant="primary" busy={busy === "compare"}
            disabled={!!busy || !accepted || expired} onClick={() => void act("compare")}>
            {t("orchestration.stagingCompare")}
          </Button>}
          {confirming && <Button data-testid="fleet-index-v3-save" variant="primary" busy={busy === "keep"}
            disabled={!!busy || !accepted || expired} onClick={() => void act("keep")}>
            {t("orchestration.indexFlagsSave")}
          </Button>}
        </> : <>
          {page.more && <Button data-testid="fleet-index-v3-next" busy={busy === "next"} disabled={!!busy}
            onClick={() => void act("next")}>{t("orchestration.recoveryNext")}</Button>}
          <Button data-testid="fleet-index-v3-inspect" variant="primary" disabled={!choice || !!busy} busy={busy === "inspect"}
            onClick={() => void act("inspect")}>{t("orchestration.indexFlagsInspect")}</Button>
        </>}
      </div>}>
      <div className="space-y-3 break-words text-xs">
        <p>{t("orchestration.indexFlagsScope", { run: target.runId })}</p>
        {!page.items.length && <p role="status">{t("orchestration.recoveryEmpty")}</p>}
        {!inspection && !!page.items.length && <label className="block">
          {t("orchestration.recoveryChoice")}
          <select data-testid="fleet-index-v3-choice" className="taomni-input w-full" value={selected} disabled={!!busy}
            onChange={(e) => choose(e.target.value)}>
            <option value="">{t("orchestration.recoveryChoose")}</option>
            {page.items.map((item) => <option key={item.worktreeId} value={item.worktreeId}>
              {item.taskId} · {item.worktreeId}
            </option>)}
          </select>
        </label>}
        {protection && <p role="status" data-testid="fleet-index-v3-block" className="text-[var(--taomni-warning-text)]">
          {t(protection.reason === "unsupported" ? "orchestration.indexFlagsUnsupported"
            : protection.reason === "conflict" ? "orchestration.stagingConflict"
            : protection.reason === "limit" ? "orchestration.indexFlagsLimit" : reasonKeys[protection.reason])}
        </p>}
        {inspection && <>
          <div className="select-text space-y-1 break-all" data-testid="fleet-index-v3-source">
            <p>{inspection.taskId} · {inspection.worktreeId} · {inspection.dispatchId}</p>
            <p>{t("orchestration.recoveryRepo")} · <bdi>{inspection.repoRoot}</bdi></p>
            <p>{t("orchestration.recoveryCheckout")} · <bdi>{inspection.checkout}</bdi></p>
            <p>{t("orchestration.recoveryBranch")} · <bdi>{inspection.branch}</bdi> · <span className="font-mono">{inspection.head}</span></p>
            <p>{t("orchestration.recoveryIntent", { date: date(inspection.startedAtMs) })}</p>
            <p>{t(inspection.gitLocked ? "orchestration.retainedLocked" : "orchestration.retainedUnlocked")}</p>
            <p>{t("orchestration.stagingDate", { date: date(inspection.checkpointAtMs) })}</p>
          </div>
          <div data-testid="fleet-index-v3-evidence">
            {inspection.indexScope.hold && <p>{t("orchestration.indexFlagsHold")}</p>}
            <p>{t(inspection.indexScope.recorded ? "orchestration.stagingRecorded" : "orchestration.stagingLegacy")}</p>
            {inspection.indexScope.observedAtMs !== null && <p>
              {t("orchestration.indexFlagsLast", { date: date(inspection.indexScope.observedAtMs) })}
            </p>}
          </div>
          {measured && <Report report={measured} />}
          {prompt && <>
            {!measured && <p>{t("orchestration.indexFlagsLimit")}</p>}
            {expired && <p role="alert" data-testid="fleet-index-v3-expired">{t("orchestration.recoveryExpired")}</p>}
            <label className="flex min-h-6 items-start gap-2" key={confirming ? "keep" : "compare"}>
              <input type="checkbox" className="taomni-checkbox" data-testid="fleet-index-v3-consent"
                disabled={expired || !!busy} checked={accepted && !expired} onChange={(event) => setAccepted(event.target.checked)} />
              {t(confirming ? "orchestration.indexFlagsAllow" : "orchestration.indexFlagsRead")}
            </label>
          </>}
        </>}
      </div>
    </Modal>}
  </>;
}
