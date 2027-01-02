import { useEffect, useState } from "react";
import { useT } from "../../../lib/i18n";
import { isMfaMigrationRequired } from "../../../lib/ipc/plugin";
import { openSettingsSection } from "../../../lib/settingsNavigation";
import { storage, type Inventory, type DatasetKind, type StorageStatus } from "../../../lib/storage";
import { useVaultStore } from "../../../stores/vaultStore";
import { VaultUnlockDialog } from "../../vault/VaultUnlockDialog";
import { Button } from "../../ui/Button";
import type { SyncProps } from "./Datasets";

import { supports, type ProviderDescriptor } from "../../../lib/storageProviders";
import { DatasetHistory, SyncControls } from "./SyncControls";
import { confirmAppDialog } from "../../../lib/appDialogs";
import { BindingInfo, Jump, Recovery } from "./ProjectBinding";
import type { Setup } from "./SpacePicker";

type Props = SyncProps & {
  connection: string;
  registered: boolean;
  provider?: ProviderDescriptor;
  status: StorageStatus;
  setup: (value: Setup) => void;
  jump: (connection: string, id: string) => void;
  expanded: string;
  expand: (value: string) => void;
};

// The discovery step is local. Only a confirmed review can publish existing
// records, including when we are resuming an interrupted first migration.
export function MigrationPanel({ connection, registered, provider, status, setup, jump, expanded, expand, datasets, run, disabled, preview }: Props) {
  const t = useT();
  const [counts, setCounts] = useState<Inventory>();
  const [epoch, setEpoch] = useState(0);
  const [failed, setFailed] = useState(false);
  const [unlock, setUnlock] = useState(false);
  const vault = useVaultStore((s) => s.state);
  const bindings = datasets.map((d) => [d.id, d.confirmed].join("/")).join(",");
  useEffect(() => {
    let alive = true;
    setFailed(false);
    setCounts(undefined);
    const timer = window.setTimeout(() => {
      void Promise.all([storage.inventory(), isMfaMigrationRequired().catch(() => false)]).then(([inventory, legacy]) => {
        if (!alive) return;
        setCounts(legacy ? { ...inventory, error: "MFA_LEGACY_MIGRATION_REQUIRED" } : inventory);
      }, () => { if (alive) setFailed(true); });
    }, 0);
    return () => { alive = false; window.clearTimeout(timer); };
  }, [vault, epoch, bindings]);

  function row(kind: DatasetKind) {
    const existing = datasets.find((v) => v.kind === kind);
    const issue = kind === "totp" ? counts?.error : null;
    const count = counts?.[kind];
    const elsewhere = existing && existing.connection !== connection;
    const allowed = existing ? supports(provider, kind, existing.managed ? "managed" : "independent")
      : supports(provider, kind, "independent") || supports(provider, kind, "managed");
    const open = (target: HTMLElement) => {
      if (!existing) setup({ scope: kind, target });
      else void run(async () => preview(kind, target, await storage.review(existing.id)));
    };
    const manage = existing && expanded === existing.id;
    return <section className="space-y-2 rounded-md border border-[var(--taomni-card-border)] p-3" data-testid={"storage-inventory-" + kind}>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <strong className="text-ui-body">{t("centralStorage." + kind)}</strong>
        <span className="text-[var(--taomni-text-muted)]">{t("centralStorage.localCount")} · {count == null || issue ? "—" : count.toLocaleString()}
          {kind === "totp" && !!counts?.excluded && " · " + t("centralStorage.sync_excluded") + " " + counts.excluded}</span>
      </div>
      {elsewhere ? <Jump item={existing} {...{ status, jump }} /> : <>
        {!allowed && <p>{t("centralStorage.CAPABILITY_UNSUPPORTED")}</p>}
        {!existing && <p>{t("centralStorage.unset")} · {t(kind === "notes" ? "centralStorage.notesHint" : "centralStorage.totpHint")}</p>}
        {existing && <div data-testid={"storage-sync-" + kind} className="space-y-2">
          {!existing.available && <p role="alert">{t("centralStorage.IDENTITY_CHANGED")}</p>}
          <div className="flex flex-wrap items-center justify-between gap-2">
            <Recovery item={existing} {...{ status, run }} disabled={disabled || !allowed} />
            <Button variant="link" data-testid={"storage-manage-" + kind} data-storage-id={existing.id}
              aria-expanded={!!manage} onClick={() => expand(manage ? "" : existing.id)}>{t("centralStorage.manage")}</Button>
          </div>
          {existing.confirmed ? <SyncControls compact source={existing} health={status.health?.[existing.id]} disabled={disabled || !allowed} run={run} />
            : <p>{t("centralStorage.FIRST_REVIEW")}</p>}
          {(manage || !existing.confirmed) && <div className="flex flex-wrap items-center gap-2">
            {manage && <BindingInfo item={existing} status={status} />}
            {manage && existing.confirmed && existing.available && provider?.capabilities.history &&
              <DatasetHistory dataset={existing} disabled={disabled || !allowed} run={run} />}
            <Button data-testid="storage-dataset-review" disabled={disabled || !allowed || !existing.available}
              onClick={(e) => open(e.currentTarget)}>{t("centralStorage.review")}</Button>
            {manage && <Button data-testid="storage-dataset-leave" disabled={disabled || !allowed} onClick={() => void run(async () => {
              if (await confirmAppDialog({ message: t("centralStorage.detachHint"), danger: true, confirmLabel: t("centralStorage.detach") })) {
                await storage.detach(existing.id);
              }
            })}>{t("centralStorage.detach")}</Button>}
          </div>}
        </div>}
        {(!existing || !existing.confirmed || manage) && <Button data-testid={"storage-migrate-" + kind}
          disabled={disabled || !allowed || !registered || !counts || !!issue || !!existing && !existing.available}
          onClick={(e) => open(e.currentTarget)}>
          {t(existing?.confirmed ? "centralStorage.reviewExisting" : existing ? "centralStorage.continueMigration" : "centralStorage.setup_" + kind)}
        </Button>}
        {issue && <span className="text-ui-warning">{t("centralStorage." + issue)}</span>}
        {issue === "VAULT_LOCKED" && <Button data-testid="storage-unlock" disabled={disabled} onClick={() => setUnlock(true)}>
          {t("centralStorage.unlock")}
        </Button>}
        {issue && issue !== "VAULT_LOCKED" && <Button data-testid="storage-open-modules" disabled={disabled}
          onClick={() => openSettingsSection("module-store")}>{t("centralStorage.manageMfa")}</Button>}
      </>}
    </section>;
  }
  return <div className="space-y-2" data-testid="storage-migration">
    {failed && <p role="alert">{t("centralStorage.inventoryFailed")}</p>}
    {row("notes")}
    {row("totp")}
    <Button data-testid="storage-inventory-refresh" variant="link" disabled={disabled} onClick={() => setEpoch((v) => v + 1)}>
      {t("centralStorage.existing")} · {t("centralStorage.refresh")}
    </Button>
    {unlock && <VaultUnlockDialog onCancel={() => setUnlock(false)} onSubmit={async (password) => {
      await useVaultStore.getState().unlock(password);
      setUnlock(false);
      setEpoch((v) => v + 1);
    }} />}
  </div>;
}
