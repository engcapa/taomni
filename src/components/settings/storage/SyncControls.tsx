import { useState } from "react";
import { CloudSync } from "lucide-react";
import { confirmAppDialog } from "../../../lib/appDialogs";
import { useT } from "../../../lib/i18n";
import { storage, type Dataset, type Space, type StorageHealth, type Snapshot, type Timeline } from "../../../lib/storage";
import { projectHealth } from "../../../lib/storageSummary";
import { useStorageStatus } from "../../../stores/storageStatusStore";
import { Button } from "../../ui/Button";
import { SettingsSwitch } from "../../ui/SettingsSwitch";
import type { Task } from "./StoragePanel";

type Actions = { run: Task; disabled: boolean };

export function SyncControls({ source, health, disabled, run, compact }: Actions & { source: Dataset | Space; health?: StorageHealth; compact?: boolean }) {
  const t = useT();
  const files = "protection" in source;
  const checked = !!source.automatic;
  const { failed, offline, status } = useStorageStatus();
  const error = health?.error;
  const issue = error && t("centralStorage." + error);
  const label = failed ? t("centralStorage.statusUnavailable")
    : issue && issue !== "centralStorage." + error ? issue
    : t("centralStorage." + projectHealth(source, health, offline));
  const first = !files && source.confirmed === false;
  const sameTask = status?.active?.sourceId === source.id && status.active.purpose !== "probe";
  return <div className={compact ? "flex flex-wrap items-center gap-2" : "space-y-2"}>
    <SettingsSwitch compact={compact} data-testid={files ? "storage-files-auto" : "storage-auto"} icon={<CloudSync size={16} />}
      label={t(files ? "centralStorage.autoFiles" : "centralStorage.automatic")}
      description={t(first ? "centralStorage.FIRST_REVIEW" : files ? "centralStorage.autoFilesHint" : "centralStorage.autoHint")}
      checked={checked} saving={failed || first || disabled || (!checked && !source.available)}
      onToggle={() => run(() => files ? storage.automaticFiles(source.id, !checked) : storage.automatic(source.id, !checked))} />
    <div className="flex flex-wrap items-center gap-2">
      <Button data-testid={files ? "storage-files-now" : "storage-dataset-now"} disabled={failed || first || disabled || !source.available || sameTask}
        onClick={() => void run(() => storage.syncNow(source.id))}>
        {t("centralStorage.syncNow")}
      </Button>
      {first && <p>{t("centralStorage.FIRST_REVIEW")}</p>}
      <span role="status" data-testid="storage-sync-health" className={error ? "text-ui-warning" : "text-[var(--taomni-text-muted)]"}>
        {label}
        {!!health?.pending && " · " + t("centralStorage.queue") + " " + health.pending}
      </span>
    </div>
  </div>;
}

function stamp(item: Snapshot) {
  return (item.created ? new Date(item.created).toLocaleString() + " · " : "") + item.version.slice(-12);
}

export function DatasetHistory({ dataset, disabled, run }: Actions & { dataset: Dataset }) {
  const t = useT();
  const [history, setHistory] = useState<Timeline>();
  const [restored, setRestored] = useState(false);

  async function load(start = 0) {
    const result = await storage.timeline(dataset.id, start);
    const previous = start && history ? history.versions : [];
    const versions = new Map([...previous, ...result.versions].map((v) => [v.version, v]));
    setHistory({ total: result.total, versions: Array.from(versions.values()) });
  }

  async function restore(item: Snapshot) {
    setRestored(false);
    const { id, review } = await storage.restore(dataset.id, item.version);
    if (id !== dataset.id) throw "STALE_REVIEW";
    const message = [
      t("centralStorage." + dataset.kind) + " · " + stamp(item),
      t("centralStorage.snapshotCount") + " " + review.snapshotCount,
      ...(["additions", "updates", "deletions"] as const).map((k) => t("centralStorage.sync_" + k) + " " + review[k]),
      ...(dataset.kind === "totp" ? [t("centralStorage.sync_excluded") + " " + review.excluded] : []),
      t("centralStorage.restoreDatasetHint"),
    ].join("\n");
    if (!await confirmAppDialog({ message, danger: true, confirmLabel: t("centralStorage.restore") })) return;
    await storage.restore(id, item.version, review.proof);
    // A failed refresh must not imply that the already committed restore failed.
    try { await load(); } finally { setRestored(true); }
  }

  return <div className="space-y-2">
    <Button data-testid="storage-dataset-history" disabled={disabled} onClick={() => {
      setRestored(false);
      if (history) setHistory(undefined);
      else void run(() => load());
    }}>{t(history ? "centralStorage.closeHistory" : "centralStorage.history")}</Button>
    {history && <section data-testid="storage-dataset-versions" className="space-y-2 border-t border-[var(--taomni-card-border)] pt-2">
      <strong>{t("centralStorage.history")} · {history.total}</strong>
      {restored && <p role="status" data-testid="storage-dataset-restored">{t("centralStorage.restored")}</p>}
      {history.versions.map((item) => <div key={item.version} className="flex flex-wrap items-center gap-2">
        <span className="select-text">{stamp(item)}</span>
        {item.current ? <strong>{t("centralStorage.current")}</strong>
          : <Button data-testid="storage-dataset-restore" disabled={disabled} onClick={() => void run(() => restore(item))}>
            {t("centralStorage.restore")}
          </Button>}
      </div>)}
      {history.total > history.versions.length && <Button disabled={disabled} data-testid="storage-dataset-more"
        onClick={() => void run(() => load(history.versions.length))}>{t("centralStorage.more")}</Button>}
    </section>}
  </div>;
}
