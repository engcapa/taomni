import { useRef, useState } from "react";
import { useT } from "../../../lib/i18n";
import { storage, type StorageStatus } from "../../../lib/storage";
import { securityError } from "../../../lib/storageSecurity";
import { projectHealth, projectName, projects, summarize, taskBytes } from "../../../lib/storageSummary";
import { useStorageProgress, useStorageStatus } from "../../../stores/storageStatusStore";
import { Button } from "../../ui/Button";
import { Modal } from "../../ui/Modal";

type Task = NonNullable<StorageStatus["active"]>;

function Progress({ active, onError }: { active: Task; onError: (error: unknown) => void }) {
  const t = useT();
  const [cancelling, setCancelling] = useState(false);
  useStorageProgress(active.purpose !== "probe");
  const key = "centralStorage." + active.phase;
  const phase = t(key) === key ? t("centralStorage.busy") : t(key);
  if (active.purpose === "probe") return <p>{t("centralStorage.statusChecking")}</p>;
  async function cancel() {
    setCancelling(true);
    try { await storage.cancel(active.id); }
    catch (e) { onError(e); setCancelling(false); }
  }
  return <div data-testid="storage-progress" className="flex flex-wrap items-center gap-2">
    <span role="status">{phase}</span>
    <progress className="max-w-full" aria-label={phase}
      value={active.total == null ? undefined : active.total === 0 ? 1 : active.done} max={active.total || 1} />
    <span>{taskBytes(active)}</span>
    <Button data-testid="storage-cancel" disabled={cancelling} onClick={() => void cancel()}>
      {t(cancelling ? "centralStorage.cancelling" : "centralStorage.cancel")}
    </Button>
  </div>;
}

export function StorageProgress({ active, onError }: { active?: StorageStatus["active"]; onError: (error: unknown) => void }) {
  if (!active || active.purpose === "probe" || (active.background && active.purpose !== "transfer")) return null;
  return <Progress key={active.id} active={active} onError={onError} />;
}

type Props = {
  status: StorageStatus;
  connection: string;
  failed?: boolean;
  onTarget: (connection: string, id: string) => void;
};

export function StorageDetails({ status, connection, onTarget, failed }: Props) {
  const t = useT();
  const { offline, refresh } = useStorageStatus();
  const trigger = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const [error, setError] = useState("");
  const state = summarize(status, offline, connection);
  const stamp = (at?: number) => at ? new Date(at).toLocaleString() : t("centralStorage.noSyncRecord");
  const items = projects(status);
  const active = status.active;
  const owner = items.find((s) => s.id === active?.sourceId);

  return <div className="flex flex-wrap items-center gap-2">
    <span data-testid="storage-summary">{t("centralStorage." + (failed ? "statusUnavailable" : state.label))}</span>
    <Button ref={trigger} data-testid="storage-details" variant="link" onClick={() => { setError(""); setOpen(true); }}>
      {t("centralStorage.syncDetails")}
    </Button>
    {open && <Modal title={t("centralStorage.syncDetails")} testId="storage-details-dialog"
      initialFocus="[data-testid=storage-details-close]" returnFocus={trigger.current} onCancel={() => setOpen(false)}
      footer={<Button data-testid="storage-details-close" onClick={() => setOpen(false)}>{t("centralStorage.close")}</Button>}>
      <div className="space-y-3 break-words text-ui-small">
        {failed && <div role="alert">{t("centralStorage.statusUnavailable")} <Button onClick={() => void refresh()}>
          {t("centralStorage.refresh")}
        </Button></div>}
        {error && <p role="alert" className="select-text text-ui-danger">{error}</p>}
        {active && !failed && <div className="space-y-1">
          {owner && <strong>{projectName(t, status, owner)}</strong>}
          <Progress key={active.id} active={active} onError={(e) => setError(securityError(t, e))} />
        </div>}
        {!items.length && !failed && <p>{t("centralStorage.statusUnbound")}</p>}
        {items.map((s) => {
          const health = status.health?.[s.id];
          const related = Object.entries(health?.linkErrors ?? {});
          return <div key={s.id} className="space-y-1 border-t border-[var(--taomni-card-border)] pt-2">
            <strong>{projectName(t, status, s)}</strong>
            {!failed && <p>{t("centralStorage." + projectHealth(s, health, offline))}</p>}
            <p>{t("centralStorage.lastCheck")} · {stamp(health?.checkedAt)}</p>
            <p>{t("centralStorage.lastSynced")} · {stamp(health?.lastSyncedAt)}</p>
            {!!health?.pending && <p>{t("centralStorage.queue")} · {health.pending}</p>}
            {!!health?.conflicts && <p>{t("centralStorage.statusConflict")} · {health.conflicts}</p>}
            {health?.error && <p className="select-text text-ui-warning">{securityError(t, health.error)}</p>}
            {!!related.length && <p>{t("centralStorage.linkIssues")} · {related.length}</p>}
            {related.map(([id, code]) => <p key={id} className="select-text text-ui-warning">{id.slice(0, 8)} · {securityError(t, code)}</p>)}
            <Button disabled={failed} onClick={() => { setOpen(false); onTarget(s.connection, s.id); }}>
              {t("centralStorage.inspectProject")}
            </Button>
          </div>;
        })}
      </div>
    </Modal>}
  </div>;
}
