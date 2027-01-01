import { useState, useRef } from "react";
import { storage, type Dataset, type DatasetKind, type SyncPlan } from "../../../lib/storage";
import { useT } from "../../../lib/i18n";
import { confirmAppDialog } from "../../../lib/appDialogs";
import { CloudSync } from "lucide-react";
import { SettingsSwitch } from "../../ui/SettingsSwitch";
import { Button } from "../../ui/Button";
import { BodyDiff } from "./BodyDiff";
import { Modal } from "../../ui/Modal";
import { backupInput } from "../backup/BackupRangeEditor";
import type { Task } from "./StoragePanel";

export interface SyncProps {
  disabled: boolean;
  run: Task;
  datasets: Dataset[];
  preview: (kind: DatasetKind, target: HTMLElement | null, result: SyncPlan) => void;
}

export function PairDataset({ connection, parent, disabled, run, datasets, preview }: SyncProps & { connection: string; parent: string }) {
  const t = useT();
  const [kind, setKind] = useState<DatasetKind>("notes");
  const [create, setCreate] = useState<boolean>();
  const [code, setCode] = useState("");
  const [password, setPassword] = useState("");
  const [saved, setSaved] = useState(false);
  const trigger = useRef<HTMLElement | null>(null);
  const bound = datasets.some((d) => d.kind === kind);
  const totp = kind === "totp";
  function close() {
    setCreate(undefined);
    setSaved(false);
    setCode("");
    setPassword("");
  }
  function pair() {
    if (create === undefined) return;
    const options = { dataset: kind, create, connection, folder: parent, code: code.trim(), password: totp ? password : null };
    close();
    void run(async () => {
      const result = await storage.pair({ op: "bind", ...options });
      preview(kind, trigger.current, result);
    });
  }
  return <div className="space-y-2 border-t border-theme-border pt-3" data-testid="storage-datasets">
    <label className="flex items-center gap-2">{t("centralStorage.dataset")}
      <select className={backupInput} data-testid="storage-dataset-kind" disabled={disabled}
        value={kind} onChange={(e) => setKind(e.target.value as DatasetKind)}>
        <option value="notes">{t("centralStorage.notes")}</option>
        <option value="totp">{t("centralStorage.totp")}</option>
      </select>
    </label>
    <p className="text-theme-muted">{t(bound ? "centralStorage.alreadyPaired" : "centralStorage.pairHint")}</p>
    <div className="flex flex-wrap gap-2">
      <Button data-testid="storage-dataset-create" disabled={disabled || bound} onClick={(e) => {
        trigger.current = e.currentTarget;
        void run(async () => { setCode(await storage.syncCode(kind)); setCreate(true); });
      }}>{t("centralStorage.createDataset")}</Button>
      {parent && <Button data-testid="storage-dataset-join" disabled={disabled || bound} onClick={(e) => {
        trigger.current = e.currentTarget;
        setCreate(false);
      }}>{t("centralStorage.joinDataset")}</Button>}
    </div>
    {create !== undefined && <Modal title={t("centralStorage." + kind)} testId="storage-dataset-dialog"
      initialFocus="input" returnFocus={trigger.current} onCancel={close} footer={<>
        <Button data-testid="storage-dataset-cancel" onClick={close}>{t("centralStorage.cancel")}</Button>
        <Button variant="primary" data-testid="storage-dataset-bind" disabled={disabled || !code.trim() || (create && !saved) || (totp && !password.trim())}
          onClick={pair}>{t("centralStorage.previewPair")}</Button>
      </>}>
      <div className="space-y-3 text-sm">
        <p>{t(totp ? "centralStorage.totpHint" : "centralStorage.notesHint")}</p>
        <label className="block">{t("centralStorage.code")} *
          <input className={backupInput} data-testid="storage-dataset-code" value={code} type={create ? "text" : "password"}
            required autoComplete="off" readOnly={create} spellCheck={false} onChange={(e) => setCode(e.target.value)} />
        </label>
        {create && <>
          <p>{t("centralStorage.codeHint")}</p>
          <label className="flex items-center gap-2"><input type="checkbox" data-testid="storage-dataset-saved" checked={saved}
            onChange={(e) => setSaved(e.target.checked)} />{t("centralStorage.saved")}</label>
        </>}
        {totp && <label className="block">{t("centralStorage.master")} *
          <input type="password" required data-testid="storage-dataset-password" className={backupInput}
            autoComplete="off" value={password} onChange={(e) => setPassword(e.target.value)} />
        </label>}
      </div>
    </Modal>}
  </div>;
}

export function DatasetList({ datasets, disabled, run, preview }: SyncProps) {
  const t = useT();
  return <>{datasets.map((d) => <div key={d.id} className="space-y-2 rounded-md border border-theme-border p-3">
    <strong>{t("centralStorage." + d.kind)} · {d.id.slice(0, 8)}</strong>
    {!d.available && <p role="alert">{t("centralStorage.IDENTITY_CHANGED")}</p>}
    {!d.automatic && <p className="text-theme-muted">{t("centralStorage.manual")}</p>}
    {d.confirmed && d.available
      ? <SettingsSwitch data-testid="storage-auto" icon={<CloudSync size={16} />} checked={!!d.automatic}
        label={t("centralStorage.automatic")} description={t("centralStorage.autoHint")} saving={disabled}
        onToggle={() => run(async () => { await storage.automatic(d.id, !d.automatic); })} />
      : <p>{t("centralStorage.FIRST_REVIEW")}</p>}
    <div className="flex flex-wrap gap-2">
      <Button data-testid="storage-dataset-review" disabled={disabled || !d.available} onClick={(e) => {
        const target = e.currentTarget;
        void run(async () => preview(d.kind, target, await storage.review(d.id)));
      }}>{t("centralStorage.review")}</Button>
      <Button data-testid="storage-dataset-leave" disabled={disabled} onClick={() => void run(async () => {
        const label = t("centralStorage.detach");
        if (await confirmAppDialog({ message: t("centralStorage.detachHint"), danger: true, confirmLabel: label })) {
          await storage.detach(d.id);
        }
      })}>{t("centralStorage.detach")}</Button>
    </div>
  </div>)}</>;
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
  const ready = review.conflicts.every((_, i) => choices[i] !== undefined);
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
      const result = await storage.review(id, { proof: review.proof, choices });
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
    <div className="space-y-3 text-sm">
      <p role="status" data-testid="storage-dataset-summary">{t(success ? "centralStorage.synced" : "centralStorage.reviewHint")}</p>
      <dl className="grid grid-cols-[1fr_auto] gap-2">
        {metrics.map((key) => <div key={key} className="contents"><dt>{t("centralStorage.sync_" + key)}</dt><dd>{review[key]}</dd></div>)}
      </dl>
      {!!review.mergedBodies && <p>{t("centralStorage.mergedBodies")} · {review.mergedBodies}</p>}
      {!success && <p>{t("centralStorage.deletionHint")}</p>}
      {!success && review.conflicts.map((c, i) => <fieldset key={i} className="space-y-2 rounded-md border border-theme-border p-2">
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
