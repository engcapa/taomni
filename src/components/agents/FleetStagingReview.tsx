import { getLocale, useT } from "../../lib/i18n";
import { compareIndex, dismissIndex, inspectIndex, type IndexInspection, type IndexReport } from "../../lib/orchestration/retainedIndex";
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
} as const satisfies Record<IndexReport["staging"]["original"], string>;

function date(value: number) {
  return new Date(value).toLocaleString(getLocale());
}

function Result({ report }: { report: IndexReport }) {
  const t = useT();
  const { staging, comparedAtMs, files, bytes, omittedDirectories } = report;
  const counts = staging.counts;
  return <div role="status" data-testid="fleet-staging-report" className="space-y-2">
    <p>{t("orchestration.stagingTotals", { time: date(comparedAtMs), entries: staging.entries, files, bytes })}</p>
    <p data-testid="fleet-staging-original">{t(originalKeys[staging.original])}</p>
    <p data-testid="fleet-staging-published">{t(staging.stagingMatchesPublished
      ? "orchestration.stagingMatches" : "orchestration.stagingDiffers")}</p>
    <p data-testid="fleet-staging-disk">{t(staging.diskMatchesPublished
      ? "orchestration.stagingDiskMatches" : "orchestration.stagingDiskDiffers")}</p>
    {omittedDirectories > 0 && <p>{t("orchestration.stagingOmitted", { count: omittedDirectories })}</p>}
    <p>{t("orchestration.stagingDelta")}</p>
    <ul data-testid="fleet-staging-counts" className="list-disc space-y-1 ps-5">
      <li>{t("orchestration.stagingSame", { count: counts.unchanged })}</li>
      <li>{t("orchestration.stagingContent", { count: counts.contentOnly })}</li>
      <li>{t("orchestration.stagingMode", { count: counts.modeOnly })}</li>
      <li>{t("orchestration.stagingBoth", { count: counts.contentAndMode })}</li>
      <li>{t("orchestration.stagingIndexOnly", { count: counts.indexOnly })}</li>
      <li>{t("orchestration.stagingDiskOnly", { count: counts.diskOnly })}</li>
    </ul>
    <p>{t("orchestration.stagingNext")}</p>
  </div>;
}

export function FleetStagingReview(props: CheckoutReviewProps) {
  const t = useT();
  const { target, disabled, page, selected, busy, notice, inspection, measured, protection, accepted, opener, cancel,
    expired, choice, act, choose, setAccepted } = useCheckoutReview<IndexInspection, IndexReport, never, Protected>(props, {
      capability: "worktree.retainedIndex", inspect: inspectIndex, compare: compareIndex, dismiss: dismissIndex,
    });

  return <>
    <Button ref={opener} data-testid="fleet-staging-open" busy={busy === "open"} disabled={!!busy || disabled || !!page}
      onClick={() => void act("open")}>{t("orchestration.stagingOpen")}</Button>
    {notice && <p role="alert" data-testid="fleet-staging-error">{t("orchestration.stagingInvalid")}</p>}
    {page && <Modal testId="fleet-staging-modal" title={t("orchestration.stagingTitle")}
      initialFocus='[data-testid="fleet-staging-cancel"]' closeLabel={t("orchestration.settingsClose")}
      onCancel={() => void act("cancel")}
      footer={<div className="flex flex-wrap gap-2">
        <Button ref={cancel} data-testid="fleet-staging-cancel" disabled={busy === "cancel" || busy === "back"}
          busy={busy === "cancel"} onClick={() => void act("cancel")}>{t("orchestration.recoveryCancel")}</Button>
        {inspection ? <>
          <Button data-testid="fleet-staging-back" disabled={!!busy} busy={busy === "back"}
            onClick={() => void act("back")}>{t("orchestration.retainedBack")}</Button>
          {!measured && <Button data-testid="fleet-staging-compare" variant="primary" busy={busy === "compare"}
            disabled={!!busy || !accepted || expired} onClick={() => void act("compare")}>
            {t("orchestration.stagingCompare")}
          </Button>}
        </> : <>
          {page.more && <Button data-testid="fleet-staging-next" busy={busy === "next"} disabled={!!busy}
            onClick={() => void act("next")}>{t("orchestration.recoveryNext")}</Button>}
          <Button data-testid="fleet-staging-inspect" variant="primary" disabled={!choice || !!busy} busy={busy === "inspect"}
            onClick={() => void act("inspect")}>{t("orchestration.stagingInspect")}</Button>
        </>}
      </div>}>
      <div className="space-y-3 break-words text-xs">
        <p>{t("orchestration.stagingScope", { run: target.runId })}</p>
        {!page.items.length && <p role="status">{t("orchestration.recoveryEmpty")}</p>}
        {!inspection && !!page.items.length && <label className="block">
          {t("orchestration.recoveryChoice")}
          <select data-testid="fleet-staging-choice" className="taomni-input w-full" value={selected} disabled={!!busy}
            onChange={(e) => choose(e.target.value)}>
            <option value="">{t("orchestration.recoveryChoose")}</option>
            {page.items.map((item) => <option key={item.worktreeId} value={item.worktreeId}>
              {item.taskId} · {item.worktreeId}
            </option>)}
          </select>
        </label>}
        {protection && <p role="status" className="text-[var(--taomni-warning-text)]" data-testid="fleet-staging-block">
          {t(protection.reason === "unsupported" ? "orchestration.stagingUnsupported"
            : protection.reason === "conflict" ? "orchestration.stagingConflict"
            : protection.reason === "limit" ? "orchestration.stagingLimit" : reasonKeys[protection.reason])}
        </p>}
        {inspection && <>
          <div className="select-text space-y-1 break-all" data-testid="fleet-staging-source">
            <p>{inspection.taskId} · {inspection.worktreeId} · {inspection.dispatchId}</p>
            <p>{t("orchestration.recoveryRepo")} · <bdi>{inspection.repoRoot}</bdi></p>
            <p>{t("orchestration.recoveryCheckout")} · <bdi>{inspection.checkout}</bdi></p>
            <p>{t("orchestration.recoveryBranch")} · <bdi>{inspection.branch}</bdi> · <span className="font-mono">{inspection.head}</span></p>
            <p>{t("orchestration.recoveryIntent", { date: date(inspection.startedAtMs) })}</p>
            <p>{t(inspection.gitLocked ? "orchestration.retainedLocked" : "orchestration.retainedUnlocked")}</p>
            <p>{t("orchestration.stagingDate", { date: date(inspection.checkpointAtMs) })}</p>
          </div>
          {inspection.indexScope.hold && <p data-testid="fleet-staging-hold" className="text-[var(--taomni-warning-text)]">
            {t(inspection.indexScope.hold === "overlap" ? "orchestration.stagingHold" : "orchestration.stagingUnresolved")}
          </p>}
          <p data-testid="fleet-staging-baseline">
            {t(inspection.indexScope.recorded ? "orchestration.stagingRecorded" : "orchestration.stagingLegacy")}
          </p>
          {measured ? <Result report={measured} /> : <>
            <p>{t("orchestration.stagingLimit")}</p>
            {expired && <p role="alert" data-testid="fleet-staging-expired">{t("orchestration.recoveryExpired")}</p>}
            <label className="flex min-h-6 items-start gap-2">
              <input type="checkbox" className="taomni-checkbox" data-testid="fleet-staging-consent"
                disabled={expired || !!busy} checked={accepted && !expired} onChange={(e) => setAccepted(e.target.checked)} />
              {t("orchestration.stagingConsent")}
            </label>
          </>}
        </>}
      </div>
    </Modal>}
  </>;
}
