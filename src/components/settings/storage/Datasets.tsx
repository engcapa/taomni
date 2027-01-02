import { useState } from "react";
import { storage, type Dataset, type DatasetKind, type SyncPlan } from "../../../lib/storage";
import { useT } from "../../../lib/i18n";
import { confirmAppDialog } from "../../../lib/appDialogs";
import { Button } from "../../ui/Button";
import { BodyDiff } from "./BodyDiff";
import { Modal } from "../../ui/Modal";
import type { Task } from "./StoragePanel";

export interface SyncProps {
  disabled: boolean;
  run: Task;
  datasets: Dataset[];
  preview: (kind: DatasetKind, target: HTMLElement | null, result: SyncPlan) => void;
}

export function useReview(run: Task, disabled: boolean) {
  const t = useT();
  const [plan, setPlan] = useState<(SyncPlan & { kind: DatasetKind; target: HTMLElement | null })>();
  const [choices, setChoices] = useState<Record<number, number>>({});
  const [success, setSuccess] = useState(false);
  const open: SyncProps["preview"] = (kind, target, result) => {
    setSuccess(false);
    setChoices({});
    setPlan({ ...result, kind, target });
  };
  const close = () => setPlan(undefined);
  if (!plan) return { open, dialog: null };
  const { review, kind, id, target } = plan;
  const metrics = ["local", ...(kind === "totp" ? ["excluded" as const] : []), "uploads", "removals", "additions", "updates", "deletions"] as const;
  const ready = !review.tagConflict && review.conflicts.every((_, i) => choices[i] !== undefined);
  function apply() {
    close();
    void run(async () => {
      const deleting = review.deletions || review.removals || review.conflicts.some((c, i) =>
        c.field === "$live" && c.options[choices[i]] === "0");
      if (deleting && !await confirmAppDialog({
        message: t("centralStorage.confirmDeletion"), danger: true, confirmLabel: t("centralStorage.acceptDeletion"),
      })) {
        setPlan({ id, kind, target, review });
        return;
      }
      const result = await storage.review(id, { proof: review.proof, choices }).catch(async (e) => {
        if (e === "STALE_REVIEW") {
          const updated = await storage.review(id).catch(() => undefined);
          if (updated) open(kind, target, updated);
        }
        throw e;
      });
      setSuccess(true);
      setPlan({ kind, target, ...result });
    });
  }
  const dialog = <Modal title={t("centralStorage." + kind)} testId="storage-dataset-review-dialog"
    initialFocus="[data-testid=storage-dataset-later]" returnFocus={target} onCancel={close} footer={<>
      <Button data-testid="storage-dataset-later" onClick={close}>{t(success ? "centralStorage.close" : "centralStorage.later")}</Button>
      {!success && <Button variant="primary" data-testid="storage-dataset-apply" disabled={disabled || !ready} onClick={apply}>
        {t("centralStorage.applySync")}
      </Button>}
    </>}>
    <div className="space-y-3 text-ui-body">
      <p role="status" data-testid="storage-dataset-summary">{t(success ? "centralStorage.synced" : "centralStorage.reviewHint")}</p>
      <dl className="grid grid-cols-[1fr_auto] gap-2">
        {metrics.map((key) => <div key={key} className="contents"><dt>{t("centralStorage.sync_" + key)}</dt><dd>{review[key]}</dd></div>)}
      </dl>
      {!!review.mergedBodies && <p>{t("centralStorage.mergedBodies")} · {review.mergedBodies}</p>}
      {review.tagConflict && <p role="alert">{t("centralStorage.TAG_CONFLICT")}</p>}
      {!success && <p>{t("centralStorage.deletionHint")}</p>}
      {!success && review.conflicts.map((c, i) => <fieldset key={i} className="space-y-2 rounded-md border border-[var(--taomni-card-border)] p-2">
        <legend className="break-all">{c.label} · {t("centralStorage.conflict_" + c.field)}</legend>
        {kind === "notes" && c.field === "body" && c.base != null && <details>
          <summary>{t("centralStorage.commonBase")}</summary>
          <p className="max-h-40 select-text overflow-auto whitespace-pre-wrap break-all">{c.base || t("centralStorage.blank")}</p>
        </details>}
        {c.options.map((value, j) => <label key={j} className="flex items-start gap-2">
          <input type="radio" name={"sync-conflict-" + i} checked={choices[i] === j} disabled={disabled}
            onChange={() => setChoices((v) => ({ ...v, [i]: j }))} />
          <span className="max-h-40 overflow-auto whitespace-pre-wrap break-all"><strong>{c.sources[j]
            ? t("centralStorage.cloudOption") + " · " + c.sources[j]?.slice(0, 8)
            : t("centralStorage.localOption")}</strong>{" "}{c.field === "$live"
            ? t(value === "1" ? "centralStorage.keepRecord" : "centralStorage.dropRecord") : value || t("centralStorage.blank")}
            {kind === "notes" && c.field === "body" && <BodyDiff original={c.base ?? c.options[0]} value={value} />}
          </span>
        </label>)}
      </fieldset>)}
    </div>
  </Modal>;
  return { open, dialog };
}
