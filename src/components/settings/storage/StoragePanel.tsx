import { useCallback, useEffect, useRef, useState } from "react";
import { useT } from "../../../lib/i18n";
import { storage, type StorageStatus, type StorageProxy } from "../../../lib/storage";
import { preferred, providerOf, registry, supports, type ProviderDescriptor } from "../../../lib/storageProviders";
import { securityError } from "../../../lib/storageSecurity";
import { confirmAppDialog } from "../../../lib/appDialogs";
import { authBlocking, observeBackupControl, useBackupControlStore } from "../../../stores/backupControlStore";
import { consumeStorageTarget, readStorageTarget, useStorageStatus } from "../../../stores/storageStatusStore";
import { Button } from "../../ui/Button";
import { AppProxyPanel } from "../AppProxyPanel";
import { BackupAuthorizationBanner } from "../backup/BackupAuthorizationBanner";
import { storageInput } from "./storageInput";
import { SpacePicker, type Setup } from "./SpacePicker";
import { useReview } from "./Datasets";
import { SpaceFiles } from "./SpaceFiles";
import { SyncControls } from "./SyncControls";
import { StorageDetails, StorageProgress } from "./StorageDetails";
import { MigrationPanel } from "./MigrationPanel";
import { SecurityPanel } from "./SecurityPanel";
import { BindingInfo, Jump, Recovery } from "./ProjectBinding";

export type Task = (work: () => Promise<void>) => Promise<void>;
export const field = "grid grid-cols-[125px_minmax(0,1fr)] items-center gap-2 text-ui-small text-[var(--taomni-text-muted)]";
type View = { provider?: string; connection: string; id?: string };
let previous: View | undefined;

export function StoragePanel() {
  const t = useT();
  const { status, failed, refresh } = useStorageStatus();
  const [view, setView] = useState<View | undefined>(readStorageTarget);
  const remembered = useRef(previous);
  const [back, setBack] = useState<{ view: View; top: number }>();
  const root = useRef<HTMLElement>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [network, setNetwork] = useState(false);
  const [custom, setCustom] = useState(false);
  const [manage, setManage] = useState(false);
  const lock = useRef(false);
  const sessions = useBackupControlStore((s) => s.sessions);
  const authorizing = sessions.some(authBlocking);
  const active = status?.active;
  const blocked = failed || busy || (!!active && !active.background) || authorizing;
  const providers = status ? registry(status) : [];
  const owner = status?.connections.find((c) => c.id === (view ?? remembered.current)?.connection);
  const initial = status && preferred(status, view?.provider);
  const providerId = owner ? providerOf(owner) : view?.provider ?? (initial ? providerOf(initial) : providers[0]?.id);
  const provider = providers.find((p) => p.id === providerId);
  const choices = status?.connections.filter((c) => providerOf(c) === providerId) ?? [];
  const current = owner ?? (!view?.connection ? initial : undefined);
  const connection = current?.id ?? "";
  const available = providers.filter((p) => p.available);
  const scroll = () => root.current?.closest<HTMLElement>(".taomni-scroll-y");

  useEffect(observeBackupControl, []);
  const previousAuth = useRef(authorizing);
  useEffect(() => {
    if (previousAuth.current && !authorizing) void refresh();
    previousAuth.current = authorizing;
  }, [authorizing, refresh]);
  useEffect(() => {
    consumeStorageTarget();
    const receive = () => {
      const target = consumeStorageTarget();
      if (target) setView(target);
    };
    window.addEventListener("taomni:storage-target", receive);
    return () => window.removeEventListener("taomni:storage-target", receive);
  }, []);
  useEffect(() => {
    if (connection) {
      previous = { provider: providerId, connection };
      if (!view) setView(previous);
    }
  }, [connection, providerId, view]);

  const run: Task = useCallback(async (work) => {
    if (lock.current) return;
    lock.current = true;
    setError("");
    setBusy(true);
    try { await work(); }
    catch (e) { setError(String(e)); }
    finally {
      await refresh();
      setBusy(false);
      lock.current = false;
    }
  }, [refresh]);

  function change(next: View) {
    setView(next);
    setError("");
    setManage(false);
  }
  function jump(account: string, id: string) {
    setBack({ view: { provider: providerId, connection }, top: scroll()?.scrollTop ?? 0 });
    change({ connection: account, id });
  }
  function connect(restart = false) {
    void run(async () => {
      await storage.connect(restart ? null : connection || null, restart, providerId);
      await useBackupControlStore.getState().refresh();
    });
  }
  function proxy(value: StorageProxy) {
    if (value.mode === "custom") { setCustom(true); return; }
    setCustom(false);
    void run(() => storage.proxy(value));
  }

  return <section ref={root} data-testid="storage-panel" aria-busy={blocked}
    className="mb-5 min-w-0 space-y-3 rounded-md border border-[var(--taomni-card-border)] bg-[var(--taomni-card-bg)] p-4 text-ui-body text-[var(--taomni-text)]">
    <div className="flex flex-wrap items-center justify-between gap-2">
      <h3 className="text-ui-title font-semibold">{t("centralStorage.title")}</h3>
      {status && <StorageDetails {...{ status, connection, failed }} onTarget={jump} />}
    </div>
    <BackupAuthorizationBanner storage />
    {error && <p role="alert" className="break-words text-ui-danger">{securityError(t, error)}</p>}
    {failed && <p role="alert">{t("centralStorage.statusUnavailable")} <Button onClick={() => void refresh()}>{t("centralStorage.refresh")}</Button></p>}
    <StorageProgress active={failed ? null : active} onError={(e) => setError(String(e))} />
    {status && <>
      {back && <Button variant="link" onClick={() => {
        change(back.view); setBack(undefined);
        requestAnimationFrame(() => { const node = scroll(); if (node) node.scrollTop = back.top; });
      }}>{t("centralStorage.goBack")}</Button>}
      {available.length > 1 || (provider && !provider.available && available.length) ?
        <label className={field}>{t("centralStorage.providerType")}
          <select className={storageInput} data-testid="storage-provider-type" value={providerId} disabled={busy || custom}
            onChange={(e) => change({ provider: e.target.value, connection: preferred(status, e.target.value)?.id ?? "" })}>
            {providers.map((p) => <option value={p.id} key={p.id}>{t(p.labelKey)}{!p.available && " · " + p.id}</option>)}
          </select>
        </label> : <div className={field}><span>{t("centralStorage.providerType")}</span>
          <strong className="text-[var(--taomni-text)]" data-testid="storage-provider-type">{provider ? t(provider.labelKey) : t("centralStorage.PROVIDER_UNAVAILABLE")}</strong>
        </div>}
      {!provider?.available && <p role="alert">{t("centralStorage." + (provider?.reasonCode ?? "PROVIDER_UNAVAILABLE"))}</p>}
      <label className={field}>{t("centralStorage.connection")}
        <select data-testid="storage-connection" className={storageInput} disabled={busy || !choices.length || custom} value={connection}
          onChange={(e) => change({ provider: providerId, connection: e.target.value })}>
          {!connection && <option value="">{t("centralStorage.choose")}</option>}
          {choices.map((c) => <option key={c.id} value={c.id}>{c.account || c.label} · {c.id.length > 12 ? c.id.slice(0, 8) + "…" + c.id.slice(-4) : c.id}</option>)}
        </select>
      </label>
      {view?.connection && !current && <p role="alert">{t("centralStorage.AUTH_REQUIRED")} · {view.connection}</p>}
      <div className="flex flex-wrap gap-2">
        <Button variant={current?.registered ? "default" : "primary"} data-testid="storage-connect"
          disabled={blocked || !provider?.available || custom || current?.detached} onClick={() => connect()}>
          {t(current?.registered ? "centralStorage.reauth" : "centralStorage.connect")}
        </Button>
        {current && <>
          <Button data-testid="storage-add-connection" disabled={blocked || custom || !provider?.available}
            onClick={() => connect(true)}>{t("centralStorage.newAccount")}</Button>
          <Button variant="link" data-testid="storage-manage-connection" aria-expanded={manage}
            onClick={() => setManage(!manage)}>{t("centralStorage.manageConnection")}</Button>
        </>}
      </div>
      {manage && current && <div className="select-text break-all">
        <p>{current.label} · {current.account} · {connection}</p>
        {!current.registered && <p>{t("centralStorage.AUTH_REQUIRED")}</p>}
        <Button data-testid="storage-resume" disabled={blocked} onClick={() => void run(() => storage.wake(undefined, { reason: "retry" }))}>
          {t("centralStorage.retryNow")}
        </Button>
      </div>}
      <Projects key={JSON.stringify([providerId, connection, current?.registered, current?.account])}
        {...{ connection, status, run, jump, provider }} account={current?.account || current?.label || ""}
        registered={!!current?.registered} disabled={blocked || custom || !provider?.available} target={view} />
      <Button data-testid="storage-network-toggle" aria-expanded={network} disabled={custom} onClick={() => setNetwork(!network)}>
        {t("centralStorage.network")}
      </Button>
      <div hidden={!network} className="space-y-2">
        <p>{t("centralStorage.allConnections")}</p>
        <label className={field}>{t("remoteBackup.proxyLabel")}
          <select data-testid="storage-proxy" data-mode={custom ? "custom" : status.proxy.mode} className={storageInput} disabled={blocked}
            value={custom ? "custom" : status.proxy.mode} onChange={(e) => proxy({ ...status.proxy, mode: e.target.value as StorageProxy["mode"] })}>
            <option value="app">{t("remoteBackup.useAppProxy")}</option>
            <option value="custom">{t("remoteBackup.proxyCustom")}</option>
            <option value="none">{t("remoteBackup.noProxy")}</option>
          </select>
        </label>
        {(custom || status.proxy.mode === "custom") && <AppProxyPanel testHost="open.feishu.cn" value={status.proxy.custom} onSave={async (value) => {
          await storage.proxy({ mode: "custom", custom: value }); setCustom(false); await refresh();
        }} />}
      </div>
    </>}
  </section>;
}

type ProjectsProps = {
  status: StorageStatus; connection: string; provider?: ProviderDescriptor; account: string;
  registered: boolean; run: Task; disabled: boolean; target?: View;
  jump: (connection: string, id: string) => void;
};

function Projects({ status, connection, provider, account, registered, run, disabled, target, jump }: ProjectsProps) {
  const t = useT();
  const [setup, setSetup] = useState<Setup>();
  const [expanded, expand] = useState("");
  const [selected, select] = useState("");
  const [serial, setSerial] = useState(0);
  const review = useReview(run, disabled);
  const spaces = status.spaces.filter((s) => s.connection === connection);
  const other = status.spaces.filter((s) => s.connection !== connection);
  const stores = status.stores?.filter((s) => s.connection === connection) ?? [];
  const datasets = status.datasets ?? [];
  const space = spaces.find((s) => s.id === selected);
  const group = useRef<HTMLDivElement>(null);
  const shared = { connection, datasets, run, disabled, preview: review.open };
  const writable = registered && !disabled && (supports(provider, "files", "independent", "encrypted") || supports(provider, "files", "managed", "encrypted"));
  useEffect(() => {
    if (!target?.id || target.connection !== connection) return;
    expand(target.id);
    select(target.id);
    const timer = window.setTimeout(() => {
      const button = Array.from(group.current?.querySelectorAll<HTMLElement>("[data-storage-id]") ?? [])
        .find((v) => v.dataset.storageId === target.id);
      button?.focus();
      button?.scrollIntoView?.({ block: "nearest" });
    }, 0);
    return () => window.clearTimeout(timer);
  }, [target, connection]);

  return <div ref={group} className="space-y-3">
    <MigrationPanel {...shared} registered={registered} {...{ provider, status, expanded, expand, jump }} setup={setSetup} />
    <section className="space-y-2 rounded-md border border-[var(--taomni-card-border)] p-3" data-testid="storage-file-projects">
      <strong className="text-ui-body">{t("centralStorage.files")}</strong>
      <p className="text-[var(--taomni-text-muted)]">{!spaces.length && t("centralStorage.unset") + " · "}{t("centralStorage.fileHint")}</p>
      <div className="flex flex-wrap gap-2">
        <Button data-testid="storage-create" variant="primary" disabled={!writable}
          onClick={(e) => setSetup({ scope: "files", create: true, target: e.currentTarget })}>{t("centralStorage.create")}</Button>
        <Button data-testid="storage-join" disabled={!writable}
          onClick={(e) => setSetup({ scope: "files", create: false, target: e.currentTarget })}>{t("centralStorage.join")}</Button>
      </div>
      {spaces.length > 0 && <label className={field}>{t("centralStorage.space")}
        <select data-testid="storage-space" className={storageInput} disabled={disabled} value={space?.id ?? ""}
          onChange={(e) => select(e.target.value)}>
          <option value="">{t("centralStorage.choose")}</option>
          {spaces.map((s) => <option key={s.id} value={s.id}>{t("centralStorage." + s.protection)} · {s.id.slice(0, 8)}</option>)}
        </select>
      </label>}
      {spaces.map((s) => <div key={s.id} className="space-y-2 border-t border-[var(--taomni-card-border)] pt-2">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="select-text break-all">{s.folder || t("centralStorage.home")} · {s.id.slice(0, 8)} · {t("centralStorage." + s.protection)}
            {" · "}{t("centralStorage.linkedCount")} {status.health?.[s.id]?.linked ?? "—"}</span>
          <Button data-testid="storage-manage-files" data-storage-id={s.id} aria-expanded={s.id === selected}
            onClick={() => select(s.id === selected ? "" : s.id)}>{t("centralStorage.manage")}</Button>
        </div>
        <Recovery item={s} {...{ status, run }} disabled={disabled || !supports(provider, "files", s.managed ? "managed" : "independent", s.protection)} />
      </div>)}
      {space && <div className="space-y-3" key={space.id}>
        <BindingInfo item={space} status={status} />
        {!space.available && <p role="alert">{t("centralStorage.IDENTITY_CHANGED")}</p>}
        {supports(provider, "files", space.managed ? "managed" : "independent", space.protection) ? <>
          {provider?.capabilities.links && <SyncControls compact source={space} health={status.health?.[space.id]} disabled={disabled} run={run} />}
          <div className="flex flex-wrap gap-2">
            <Button data-testid="storage-refresh" disabled={disabled || !space.available}
              onClick={() => setSerial((v) => v + 1)}>{t("centralStorage.refresh")}</Button>
            <Button data-testid="storage-leave" disabled={disabled} onClick={() => void run(async () => {
              if (!await confirmAppDialog({ message: t("centralStorage.leaveNote"), danger: true, confirmLabel: t("centralStorage.leave") })) return;
              await storage.file(space.id, { kind: "leave" }); select("");
            })}>{t("centralStorage.leave")}</Button>
          </div>
          <SpaceFiles links={!!provider?.capabilities.links} versions={!!provider?.capabilities.history} health={status.health?.[space.id]} {...{ space, serial, disabled, run }} />
        </> : <p>{t("centralStorage.CAPABILITY_UNSUPPORTED")}</p>}
      </div>}
      {!!other.length && <details>
        <summary>{t("centralStorage.otherFiles")} ({other.length})</summary>
        {other.map((item) => <Jump key={item.id} {...{ status, item, jump }} />)}
      </details>}
    </section>
    {connection && provider?.capabilities.devices && <SecurityPanel {...shared} provider={provider.id}
      {...{ registered, spaces, stores, select }} />}
    {setup && provider && <SpacePicker {...shared} {...{ provider, setup, spaces, stores, account, select }} close={() => setSetup(undefined)} />}
    {review.dialog}
  </div>;
}
