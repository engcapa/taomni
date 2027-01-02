import { useRef, useState } from "react";
import { useT } from "../../../lib/i18n";
import type { Space } from "../../../lib/storage";
import { security, securityError, type Catalog, type Item, type Migration, type Scope, type Store } from "../../../lib/storageSecurity";
import { Button } from "../../ui/Button";
import type { SyncProps } from "./Datasets";
import type { Ask } from "./SecurityDialog";

interface Props extends SyncProps {
  project?: Scope;
  joining?: boolean;
  connection: string;
  store: Store;
  spaces: Space[];
  ask: Ask;
  select: (id: string) => void;
  detached: () => void;
}

export function ManagedCatalog({ project, joining, store, connection, disabled, run, datasets, spaces, ask, select, preview, detached }: Props) {
  const t = useT();
  const id = store.id;
  const [catalog, setCatalog] = useState<Catalog>();
  const [selected, setSelected] = useState<string[]>([]);
  const [plan, setPlan] = useState<Migration>();
  const [error, setError] = useState("");
  const [updated, setUpdated] = useState(false);
  const refresh = useRef<HTMLButtonElement>(null);
  const scopes = ["notes", "totp", "files"] as const;
  const local = [...datasets, ...spaces];
  const enabled = (item: Item) => local.some((entry) => entry.id === item.id && entry.managed === id);
  const confirmed = (item: Item) => item.scope === "files" || (datasets.find((d) => d.id === item.id)?.confirmed ?? item.confirmed);
  const active = local.some((entry) => entry.managed === id);
  const occupied = (scope: Scope) => scope !== "files" && datasets.some((d) => d.kind === scope);
  const label = (item: Item) => [t("centralStorage." + item.scope), item.folder || t("centralStorage.home"), item.id].join(" · ");

  async function load() {
    setError("");
    setSelected([]);
    setPlan(undefined);
    try {
      const next = await security(connection, { op: "catalog", id });
      setCatalog(next);
    } catch (e) {
      setCatalog(undefined);
      setError(securityError(t, e));
    }
  }

  function activate(target: HTMLElement, scope: Scope, item?: Item) {
    const title = item ? t("centralStorage.enableItem") : t("centralStorage.add_" + scope);
    ask({ title, target, children: <div className="space-y-2 break-all">
      <p>{t("centralStorage." + scope)} · {connection} · {store.folder} · {id}</p>
      {item && <p>{label(item)}</p>}
      <p>{t("centralStorage.sharedScope")} {t("centralStorage.unchanged")}</p>
      <p>{t(scope === "files" ? "centralStorage.managedFiles" : "centralStorage.managedReview")}</p>
    </div>, action: async ({ password }, current) => {
      const result = item
        ? await security(connection, { op: "enable", id, item: item.id, password })
        : await security(connection, { op: "add", id, scope, password });
      if (!current()) return;
      setUpdated(false);
      await load();
      if (!current()) return;
      if (scope === "files") select(result.id);
      else if (result.review) preview(scope, refresh.current, { id: result.id, review: result.review });
    } });
  }

  function migrate(target: HTMLElement, previous?: Migration) {
    const items = [...selected];
    const title = t(previous ? "centralStorage.confirmKeys" : "centralStorage.previewKeys");
    ask({ title, target, children: <div className="space-y-2 break-all">
      <p>{t("centralStorage.migrationSecurity")}</p>
      <p>{t("centralStorage.destinationStore")} · {id}</p>
      {catalog?.available.filter((item) => items.includes(item.id)).map((item) => <p key={item.id}>{label(item)}</p>)}
      {previous && <p>{summary(previous)}</p>}
    </div>, action: async ({ password }, current) => {
      try {
        const result = await security(connection, { op: "migrate", id, items, password, proof: previous?.proof ?? null });
        if (!current()) return;
        if (result.committed) {
          setUpdated(true);
          await load();
        } else {
          setPlan(result);
          setUpdated(false);
        }
      } catch (e) {
        if (current()) {
          setPlan(undefined);
          if (previous) await load();
        }
        throw e;
      }
    } });
  }

  function summary(report: Migration) {
    return [
      t("centralStorage.selectedItems"), report.count,
      t("centralStorage.checkedVersions"), report.versions,
      t("centralStorage.queue"), report.pending,
    ].join(" · ");
  }

  function toggle(item: Item) {
    setPlan(undefined);
    setUpdated(false);
    setSelected((prev) => prev.includes(item.id) ? prev.filter((v) => v !== item.id) : [...prev, item.id]);
  }

  return <div className="space-y-2">
    <Button data-testid="storage-security-catalog" ref={refresh} disabled={disabled} onClick={() => {
      setUpdated(false);
      void run(load);
    }}>{t("centralStorage.loadCatalog")}</Button>
    {error && <p className="text-ui-danger" role="alert">{error}</p>}
    {updated && <p role="status" data-testid="storage-security-migrated">{t("centralStorage.migratedKeys")}</p>}
    {catalog && <div data-testid="storage-security-items" className="space-y-2">
      <strong>{t("centralStorage.devices")}</strong>
      {catalog.devices.map((device) => <p key={device.id} className="break-all">
        {device.name} · {device.platform} · {device.id}
        {device.id === catalog.self && " · " + t("centralStorage.thisDevice")}
      </p>)}
      <strong>{t("centralStorage.managedItems")}</strong>
      <p className="text-[var(--taomni-text-muted)]">{t("centralStorage.managedHint")}</p>
      {catalog.items.filter((item) => !project || project === item.scope).map((item) => <div key={item.id} className="flex flex-wrap items-center gap-2" data-testid="storage-security-item" data-scope={item.scope}>
        <span className="break-all">{label(item)}</span>
        {enabled(item)
          ? <span>{t(confirmed(item) ? "centralStorage.enabledHere" : "centralStorage.FIRST_REVIEW")}</span>
          : catalog.available.some((entry) => entry.id === item.id)
            ? <span>{t("centralStorage.upgradeLocalBinding")}</span>
          : occupied(item.scope)
            ? <span>{t("centralStorage.alreadyPaired")}</span>
            : <Button data-testid="storage-security-enable" data-scope={item.scope} disabled={disabled}
              onClick={(e) => activate(e.currentTarget, item.scope, item)}>{t("centralStorage.enableItem")}</Button>}
      </div>)}
      <div className="flex flex-wrap gap-2">
        {scopes.map((scope) => {
          if (joining || (project && project !== scope)) return null;
          if (scope !== "files" && (occupied(scope) || catalog.items.some((item) => item.scope === scope))) return null;
          return <Button key={scope} data-testid={"storage-security-add-" + scope} disabled={disabled}
            onClick={(e) => activate(e.currentTarget, scope)}>{t("centralStorage.add_" + scope)}</Button>;
        })}
      </div>
      {!project && <>
      {catalog.available.length > 0 && <div className="space-y-2 border-t border-[var(--taomni-card-border)] pt-2">
        <strong>{t("centralStorage.migrateTitle")}</strong>
        <p>{t("centralStorage.migrationSecurity")}</p>
        {catalog.available.map((item) => <label key={item.id} className="flex min-h-6 items-center gap-2">
          <input type="checkbox" className="taomni-checkbox" data-testid="storage-security-include"
            checked={selected.includes(item.id)} disabled={disabled || item.original} onChange={() => toggle(item)} />
          <span className="break-all">{label(item)} · {t(item.original ? "centralStorage.ORIGINAL_REQUIRES_COPY" : "centralStorage.encrypted")}</span>
        </label>)}
        <Button data-testid="storage-security-migrate" disabled={disabled || !selected.length}
          onClick={(e) => migrate(e.currentTarget)}>{t("centralStorage.previewKeys")}</Button>
        {plan && <>
          <p data-testid="storage-security-plan" role="status">{summary(plan)}</p>
          <Button data-testid="storage-security-confirm-migration" disabled={disabled || !plan.proof}
            onClick={(e) => migrate(e.currentTarget, plan)}>{t("centralStorage.confirmKeys")}</Button>
        </>}
      </div>}
      <p className="text-[var(--taomni-text-muted)]">{t(active ? "centralStorage.BINDINGS_ACTIVE" : "centralStorage.detachStoreRisk")}</p>
      <Button data-testid="storage-security-detach" variant="danger" disabled={disabled || active}
        onClick={(e) => ask({ title: t("centralStorage.detachStore"), target: e.currentTarget, danger: true,
          children: <p className="break-all">{id} · {t("centralStorage.detachStoreRisk")}</p>,
          action: async ({ password }, current) => {
            const result = await security(connection, { op: "detach", id, password });
            if (current() && result.detached) detached();
          } })}>{t("centralStorage.detachStore")}</Button>
      </>}
    </div>}
  </div>;
}
