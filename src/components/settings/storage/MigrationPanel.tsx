import { useEffect, useState } from "react";
import { useT } from "../../../lib/i18n";
import { isMfaMigrationRequired } from "../../../lib/ipc/plugin";
import { openSettingsSection } from "../../../lib/settingsNavigation";
import { storage, type Inventory, type DatasetKind, type Folder } from "../../../lib/storage";
import { useVaultStore } from "../../../stores/vaultStore";
import { VaultUnlockDialog } from "../../vault/VaultUnlockDialog";
import { Button } from "../../ui/Button";
import { usePairing, type SyncProps } from "./Datasets";

type Props = SyncProps & { connection: string; folder?: Folder };

// The discovery step is local. Only a confirmed review can publish existing
// records, including when we are resuming an interrupted first migration.
export function MigrationPanel({ connection, folder, datasets, run, disabled, preview }: Props) {
  const t = useT();
  const [counts, setCounts] = useState<Inventory>();
  const [epoch, setEpoch] = useState(0);
  const [failed, setFailed] = useState(false);
  const [unlock, setUnlock] = useState(false);
  const vault = useVaultStore((s) => s.state);
  const pairing = usePairing({ connection, folder, disabled, run, preview });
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
    if (existing && existing.connection !== connection) return null;
    const issue = kind === "totp" ? counts?.error : null;
    const count = counts?.[kind];
    return <div className="flex flex-wrap items-center gap-2" data-testid={"storage-inventory-" + kind}>
      <span>{t("centralStorage." + kind)} · {count == null ? "—" : count.toLocaleString()}</span>
      {kind === "totp" && !!counts?.excluded && <span className="text-theme-muted">
        {t("centralStorage.sync_excluded")} · {counts.excluded}
      </span>}
      <Button data-testid={"storage-migrate-" + kind} disabled={disabled || !connection || !counts || !!issue || !!existing && !existing.available}
        onClick={(e) => {
          const target = e.currentTarget;
          if (existing) {
            void run(async () => preview(kind, target, await storage.review(existing.id)));
          } else {
            pairing.start(kind, target, true);
          }
        }}>
        {t(existing?.confirmed ? "centralStorage.reviewExisting" : existing ? "centralStorage.continueMigration" : "centralStorage.migrate_" + kind)}
      </Button>
      {issue && <span className="text-ui-warning">{t("centralStorage." + issue)}</span>}
      {issue === "VAULT_LOCKED" && <Button data-testid="storage-unlock" disabled={disabled} onClick={() => setUnlock(true)}>
        {t("centralStorage.unlock")}
      </Button>}
      {issue && issue !== "VAULT_LOCKED" && <Button data-testid="storage-open-modules" disabled={disabled} onClick={() => openSettingsSection("module-store")}>
        {t("centralStorage.manageMfa")}
      </Button>}
    </div>;
  }

  return <section className="space-y-2 rounded-md border border-theme-border p-3" data-testid="storage-migration">
    <div className="flex flex-wrap items-center gap-2">
      <strong>{t("centralStorage.existing")}</strong>
      <Button data-testid="storage-inventory-refresh" disabled={disabled} onClick={() => setEpoch((v) => v + 1)}>
        {t("centralStorage.refresh")}
      </Button>
    </div>
    {failed && <p role="alert">{t("centralStorage.inventoryFailed")}</p>}
    <p className="text-theme-muted">{t(connection ? "centralStorage.migrationHint" : "centralStorage.connectFirst")}</p>
    {row("notes")}
    {row("totp")}
    {pairing.dialog}
    {unlock && <VaultUnlockDialog onCancel={() => setUnlock(false)} onSubmit={async (password) => {
      await useVaultStore.getState().unlock(password);
      setUnlock(false);
      setEpoch((v) => v + 1);
    }} />}
  </section>;
}
