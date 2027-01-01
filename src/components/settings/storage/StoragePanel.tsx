import { useCallback, useEffect, useRef, useState } from "react";
import { useT } from "../../../lib/i18n";
import { storage, type StorageStatus, type StorageProxy } from "../../../lib/storage";
import { watchStorage } from "../../../lib/storageSignals";
import { confirmAppDialog } from "../../../lib/appDialogs";
import { authBlocking, observeBackupControl, useBackupControlStore } from "../../../stores/backupControlStore";
import { Button } from "../../ui/Button";
import { AppProxyPanel } from "../AppProxyPanel";
import { BackupAuthorizationBanner } from "../backup/BackupAuthorizationBanner";
import { backupInput } from "../backup/BackupRangeEditor";
import { SpacePicker } from "./SpacePicker";
import { DatasetList, useReview } from "./Datasets";
import { SpaceFiles } from "./SpaceFiles";
import { SyncControls } from "./SyncControls";

export type Task = (work: () => Promise<void>) => Promise<void>;
export const field = "grid grid-cols-[125px_minmax(0,1fr)] items-center gap-2 text-xs text-theme-muted";

export function StoragePanel() {
  const t = useT();
  const [status, setStatus] = useState<StorageStatus>();
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [connection, setConnection] = useState("");
  const [selected, setSelected] = useState("");
  const [custom, setCustom] = useState(false);
  const [serial, setSerial] = useState(0);
  const lock = useRef(false);
  const revision = useRef(0);
  const sessions = useBackupControlStore((s) => s.sessions);
  const authorizing = sessions.some(authBlocking);
  const active = status?.active;
  const blocked = busy || (!!active && !active.background) || authorizing;
  const current = status?.connections.find((c) => c.id === connection);
  const spaces = status?.spaces.filter((s) => s.connection === connection) ?? [];
  const space = spaces.find((s) => s.id === selected);

  const refresh = useCallback(async () => {
    const request = ++revision.current;
    const next = await storage.status();
    if (request !== revision.current) return;
    setStatus(next);
    setConnection((id) => next.connections.some((c) => c.id === id) ? id : next.connections[0]?.id ?? "");
  }, []);

  useEffect(observeBackupControl, []);
  useEffect(() => {
    // A quick background pass emits start and finish. Coalesce those signals
    // so it cannot move or disable the control under an in-flight click.
    // Foreground work and cancellation keep their immediate progress UI.
    let timer: number | undefined;
    const stop = watchStorage(() => {
      if (lock.current || timer !== undefined) return;
      timer = window.setTimeout(() => {
        timer = undefined;
        if (!lock.current) void refresh().catch((e) => setError(String(e)));
      }, 300);
    });
    return () => { stop(); window.clearTimeout(timer); };
  }, [refresh]);
  useEffect(() => {
    void refresh().catch((e) => setError(String(e)));
    return () => { revision.current++; };
  }, [refresh, authorizing]);
  useEffect(() => {
    if (!busy && !active) return;
    const timer = window.setInterval(() => void refresh().catch((e) => setError(String(e))), 750);
    return () => window.clearInterval(timer);
  }, [active?.id, busy, refresh]);

  const run: Task = useCallback(async (work) => {
    if (lock.current) return;
    lock.current = true;
    setError("");
    setBusy(true);
    try { await work(); }
    catch (e) { setError(String(e)); }
    finally {
      await refresh().catch((e) => setError(String(e)));
      setBusy(false);
      lock.current = false;
    }
  }, [refresh]);

  const review = useReview(run, blocked);

  function connect(restart = false) {
    void run(async () => {
      await storage.connect(restart ? null : connection || null, restart);
      await useBackupControlStore.getState().refresh();
    });
  }

  function proxy(value: StorageProxy) {
    if (value.mode === "custom") { setCustom(true); return; }
    setCustom(false);
    void run(() => storage.proxy(value));
  }

  function showError(code: string) {
    const key = "centralStorage." + code;
    return /^[A-Z_]+$/.test(code) && t(key) !== key ? t(key) : t("centralStorage.error");
  }

  return <section data-testid="storage-panel" aria-busy={blocked} className="mb-5 space-y-3 rounded-md border border-theme-border bg-theme-panel p-4 text-xs text-theme-text">
    <p className="text-theme-muted">{t("centralStorage.intro")}</p>
    <BackupAuthorizationBanner storage />
    {error && <p role="alert" className="break-words text-ui-danger">{showError(error)}</p>}
    {(active || busy) && <div role="status" className="flex flex-wrap items-center gap-2">
      <span>{active ? t("centralStorage." + active.phase) : t("centralStorage.busy")}</span>
      {active && <>
        <progress aria-label={t("centralStorage.busy")} value={active.total != null ? active.done : undefined} max={active.total || 1} />
        <span>{active.done.toLocaleString()} B{active.total != null && ` / ${active.total.toLocaleString()} B · ${active.total ? Math.floor(100 * active.done / active.total) : 100}%`}</span>
        <Button data-testid="storage-cancel" onClick={() => void storage.cancel(active.id).catch((e) => setError(String(e)))}>{t("centralStorage.cancel")}</Button>
      </>}
    </div>}
    {!status && <Button onClick={() => void run(refresh)}>{t("centralStorage.refresh")}</Button>}
    {status && <>
      {(spaces.length > 0 || !!status.datasets?.length) && <div className="space-y-1" aria-live="polite">
        <p className="text-theme-muted">{t("centralStorage.autoResume")}</p>
        {[...spaces, ...(status.datasets ?? []).filter((d) => d.connection === connection)].map(({ id }) => {
          const state = status.health?.[id];
          return state && (state.error || state.conflicts || state.pending) ? <p key={id} className="select-text text-ui-warning">
            {id.slice(0, 8)} · {state.error ? showError(state.error) : state.conflicts ? t("centralStorage.conflict") : t("centralStorage.statusWaiting")}
            {!!state.pending && " · " + t("centralStorage.queue") + " " + state.pending}
          </p> : null;
        })}
        <Button data-testid="storage-resume" disabled={blocked} onClick={() => void run(storage.wake)}>{t("centralStorage.retryNow")}</Button>
      </div>}
      <label className={field}>{t("remoteBackup.proxyLabel")}
        <select data-testid="storage-proxy" data-mode={custom ? "custom" : status.proxy.mode} className={backupInput} disabled={blocked} value={custom ? "custom" : status.proxy.mode} onChange={(e) => proxy({ ...status.proxy, mode: e.target.value as StorageProxy["mode"] })}>
          <option value="app">{t("remoteBackup.useAppProxy")}</option>
          <option value="custom">{t("remoteBackup.proxyCustom")}</option>
          <option value="none">{t("remoteBackup.noProxy")}</option>
        </select>
      </label>
      {(custom || status.proxy.mode === "custom") && <AppProxyPanel testHost="open.feishu.cn" value={status.proxy.custom} onSave={async (value) => {
        await storage.proxy({ mode: "custom", custom: value }); setCustom(false); await refresh();
      }} />}
      <label className={field}>{t("centralStorage.connection")}
        <select data-testid="storage-connection" className={backupInput} disabled={blocked || !status.connections.length} value={connection} onChange={(e) => { setConnection(e.target.value); setSelected(""); setError(""); }}>
          {!status.connections.length && <option value="">{t("centralStorage.choose")}</option>}
          {status.connections.map((c) => <option key={c.id} value={c.id}>{c.account || c.label} · {c.id.slice(0, 8)}</option>)}
        </select>
      </label>
      <div className="flex flex-wrap gap-2">
        <Button variant={current?.registered ? "default" : "primary"} data-testid="storage-connect" disabled={blocked || custom || current?.detached} onClick={() => connect()}>{t(current?.registered ? "centralStorage.reauth" : "centralStorage.connect")}</Button>
        {current && <Button data-testid="storage-add-connection" disabled={blocked || custom} onClick={() => connect(true)}>{t("centralStorage.newAccount")}</Button>}
      </div>
      {!custom && <SpacePicker key={JSON.stringify([connection, current?.registered, current?.account])} account={connection} spaces={spaces}
        stores={status.stores?.filter((store) => store.connection === connection) ?? []} connection={current?.registered ? connection : ""}
        datasets={status.datasets ?? []} disabled={blocked} run={run} preview={review.open} select={setSelected} />}
      {(current?.registered || current?.detached || spaces.length > 0) && !custom && <>
        <DatasetList health={status.health} datasets={(status.datasets ?? []).filter((d) => d.connection === connection)} disabled={blocked} run={run} preview={review.open} />
        {review.dialog}
        {spaces.length > 0 && <label className={field}>{t("centralStorage.space")}
          <select data-testid="storage-space" className={backupInput} value={selected} disabled={blocked} onChange={(e) => { setSelected(e.target.value); setError(""); }}>
            <option value="">{t("centralStorage.choose")}</option>
            {spaces.map((s) => <option key={s.id} value={s.id}>{t("centralStorage." + s.protection)} · {s.id.slice(0, 8)}</option>)}
          </select>
        </label>}
        {space && <div className="space-y-3">
          {!space.available && <p role="alert">{t("centralStorage.IDENTITY_CHANGED")}</p>}
          <SyncControls source={space} health={status.health?.[space.id]} disabled={blocked} run={run} />
          <div className="flex flex-wrap gap-2">
            <Button data-testid="storage-refresh" disabled={blocked || !space.available} onClick={() => setSerial((v) => v + 1)}>{t("centralStorage.refresh")}</Button>
            <Button data-testid="storage-leave" disabled={blocked} onClick={() => void run(async () => {
              if (!await confirmAppDialog({ message: t("centralStorage.leaveNote"), danger: true, confirmLabel: t("centralStorage.leave") })) return;
              await storage.file(space.id, { kind: "leave" }); setSelected("");
            })}>{t("centralStorage.leave")}</Button>
          </div>
          <SpaceFiles key={space.id} health={status.health?.[space.id]} space={space} serial={serial} disabled={blocked} run={run} />
        </div>}
      </>}
    </>}
  </section>;
}
