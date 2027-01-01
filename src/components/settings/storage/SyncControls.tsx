import { useState } from "react";
import { CloudSync } from "lucide-react";
import { confirmAppDialog } from "../../../lib/appDialogs";
import { useT } from "../../../lib/i18n";
import { storage, type Dataset, type Space, type StorageHealth, type Snapshot, type Timeline } from "../../../lib/storage";
import { Button } from "../../ui/Button";
import { SettingsSwitch } from "../../ui/SettingsSwitch";
import type { Task } from "./StoragePanel";

type Actions = { run: Task; disabled: boolean };

export function SyncControls({ source, health, disabled, run }: Actions & { source: Dataset | Space; health?: StorageHealth }) {
  const t = useT();
  const files = "protection" in source;
  const checked = !!source.automatic;
  const error = health?.error;
  const issue = error && t("centralStorage." + error);
  const label = !source.available ? t("centralStorage.statusAuth")
    : issue && issue !== "centralStorage." + error ? issue
    : error ? t("centralStorage.statusAttention")
    : health?.conflicts ? t("centralStorage.statusConflict")
    : health?.pending ? t("centralStorage.statusWaiting")
    : !checked ? t("centralStorage.statusManual")
    : !health?.checkedAt ? t("centralStorage.statusChecking") : t("centralStorage.statusReady");
  return <div className="space-y-2">
    <SettingsSwitch data-testid={files ? "storage-files-auto" : "storage-auto"} icon={<CloudSync size={16} />}
      label={t(files ? "centralStorage.autoFiles" : "centralStorage.automatic")}
      description={t(files ? "centralStorage.autoFilesHint" : "centralStorage.autoHint")}
      checked={checked} saving={disabled || (!checked && !source.available)}
      onToggle={() => run(() => files ? storage.automaticFiles(source.id, !checked) : storage.automatic(source.id, !checked))} />
    <div className="flex flex-wrap items-center gap-2">
      <Button data-testid={files ? "storage-files-now" : "storage-dataset-now"} disabled={disabled || !source.available}
        onClick={() => void run(() => storage.syncNow(source.id))}>
        {t("centralStorage.syncNow")}
      </Button>
      <span role="status" data-testid="storage-sync-health" className={error ? "text-ui-warning" : "text-theme-muted"}>
        {label}
        {!!health?.pending && " · " + t("centralStorage.queue") + " " + health.pending}
        {!!health?.checkedAt && " · " + t("centralStorage.lastCheck") + " " + new Date(health.checkedAt).toLocaleString()}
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
    {history && <section data-testid="storage-dataset-versions" className="space-y-2 border-t border-theme-border pt-2">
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
