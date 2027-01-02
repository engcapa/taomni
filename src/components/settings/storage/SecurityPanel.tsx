import { useCallback, useEffect, useRef, useState } from "react";
import { useT } from "../../../lib/i18n";
import type { LocalStore, Space } from "../../../lib/storage";
import { security, securityError, type Discovery, type Recovery, type Scope, type Store } from "../../../lib/storageSecurity";
import { requireVaultUnlock, useVaultStore, vaultSessionIsCurrent } from "../../../stores/vaultStore";
import { Button } from "../../ui/Button";
import { VaultSetupDialog } from "../../vault/VaultSetupDialog";
import { VaultUnlockDialog } from "../../vault/VaultUnlockDialog";
import { LocationPicker, useLocation } from "./LocationPicker";
import type { SyncProps } from "./Datasets";
import { DevicePairing } from "./DevicePairing";
import { ManagedCatalog } from "./ManagedCatalog";
import { RecoveryDialog, type DisplayedRecovery } from "./RecoveryDialog";
import { SecurityDialog, type Ask, type Challenge, type Credentials } from "./SecurityDialog";

interface Props extends SyncProps {
  connection: string;
  registered: boolean;
  provider: string;
  project?: Scope;
  joining?: boolean;
  spaces: Space[];
  stores: LocalStore[];
  select: (id: string) => void;
}

export function SecurityPanel(props: Props) {
  const t = useT();
  const [open, setOpen] = useState(!!props.project);
  const place = useLocation(props.connection, props.provider);
  const parent = place.parent;
  const breadcrumb = [t("centralStorage.home"), ...place.path.map((f) => f.name), parent].filter(Boolean).join(" / ");
  const [gate, setGate] = useState<"empty" | "locked">();
  const epoch = useVaultStore((s) => s.securityEpoch);
  const unlocked = useVaultStore((s) => s.state === "unlocked" && !s.transitionPending && !s.requiresUnlock);
  const alive = useRef(false);
  useEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);

  function start() {
    void props.run(async () => {
      await useVaultStore.getState().refresh();
      if (!alive.current) return;
      const { state } = useVaultStore.getState();
      if (state === "unlocked") setOpen(true);
      else setGate(state);
    });
  }

  function ready() {
    setGate(undefined);
    setOpen(true);
  }

  return <section className="space-y-2" data-testid="storage-security">
    {!props.project && <Button data-testid="storage-security-open" disabled={props.disabled} aria-expanded={open}
      onClick={() => open ? setOpen(false) : start()}>
      {t(open ? "centralStorage.closeSecurity" : "centralStorage.security")}
    </Button>}
    {gate === "empty" && <VaultSetupDialog onCancel={() => setGate(undefined)}
      onSubmit={async (password) => { await useVaultStore.getState().init(password); ready(); }} />}
    {gate === "locked" && <VaultUnlockDialog reason={t("centralStorage.reverify")} onCancel={() => setGate(undefined)}
      onSubmit={async (password) => { await useVaultStore.getState().unlock(password); ready(); }} />}
    {open && !unlocked && !gate && <Button data-testid="storage-security-unlock" disabled={props.disabled} onClick={start}>
      {t("centralStorage.unlock")}
    </Button>}
    {open && unlocked && <>
      {props.registered && <Button data-testid="storage-browse" disabled={props.disabled}
        onClick={() => place.browse(place.requested ? null : [])}>{t(place.requested ? "centralStorage.close" : "centralStorage.folders")}</Button>}
      <LocationPicker location={place} disabled={props.disabled} />
      {(!place.requested || place.folders) && <SecurityArea key={JSON.stringify([epoch, parent])}
        {...props} parent={parent} breadcrumb={breadcrumb} epoch={epoch} />}
    </>}
  </section>;
}

function SecurityArea({ project, joining, connection, registered, parent, breadcrumb, spaces, stores, datasets, select, disabled, run, preview, epoch }: Props & { epoch: number; parent: string; breadcrumb: string }) {
  const t = useT();
  const alive = useRef(false);
  const serial = useRef(0);
  const [prompt, setPrompt] = useState<Challenge>();
  const [recovery, setRecovery] = useState<DisplayedRecovery>();
  const [discovery, setDiscovery] = useState<Discovery>();
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  const [working, setWorking] = useState(false);
  const close = useCallback(() => setRecovery(undefined), []);
  const current = () => alive.current && vaultSessionIsCurrent(epoch);
  const local = datasets.filter((item) => item.connection === connection);
  const bindings = [
    ...local.map((item) => ({ ...item, scope: item.kind })),
    ...spaces.map((item) => ({ ...item, scope: "files" as const })),
  ];

  useEffect(() => {
    alive.current = true;
    const clear = () => {
      serial.current++;
      close();
      setPrompt((old) => old?.secretResult ? undefined : old);
    };
    const hidden = () => { if (document.hidden) clear(); };
    window.addEventListener("blur", clear);
    document.addEventListener("visibilitychange", hidden);
    return () => {
      alive.current = false;
      serial.current++;
      window.removeEventListener("blur", clear);
      document.removeEventListener("visibilitychange", hidden);
    };
  }, [close]);

  const ask: Ask = (next) => {
    setMessage("");
    setError("");
    setPrompt(next);
  };

  function fail(reason: unknown) {
    if (!current()) return;
    if (reason === "VAULT_LOCKED") requireVaultUnlock();
    else setError(securityError(t, reason));
  }

  function submit(values: Credentials) {
    if (!prompt || !current()) return;
    const stamp = serial.current;
    const valid = () => current() && (!prompt.secretResult || serial.current === stamp);
    void run(async () => {
      setWorking(true);
      setError("");
      try {
        await prompt.action(values, valid);
        if (valid()) setPrompt(undefined);
      } catch (e) {
        if (valid()) {
          if (e === "CANCELLED") setPrompt(undefined);
          else fail(e);
        }
      } finally { setWorking(false); }
    });
  }

  function discover() {
    void run(async () => {
      setError("");
      setMessage("");
      setDiscovery(undefined);
      try {
        const result = await security(connection, { op: "discover", parent });
        if (current()) setDiscovery(result);
      } catch (e) { fail(e); }
    });
  }

  function show(value: Recovery, target: HTMLElement | null, label: string, creating = false) {
    const ttl = Math.min(30, value.ttl);
    if (!Number.isFinite(ttl) || ttl <= 0) throw "RECOVERY_MISSING";
    setRecovery({ ...value, expires: Date.now() + ttl * 1000, target, label, creating });
  }

  function reveal(id: string, scope: Scope | "store", label: string) {
    return <Button data-testid={"storage-reveal-" + scope} disabled={disabled}
      onClick={(e) => {
        const target = e.currentTarget;
        ask({ title: t("centralStorage.revealCode"), target, children: label, secretResult: true,
          action: async ({ password }, valid) => {
            const result = await security(connection, { op: "reveal", id, scope, password });
            if (result.id !== id) throw "IDENTITY_CHANGED";
            if (valid()) show(result, target, label);
          } });
      }}>{t("centralStorage.revealCode")}</Button>;
  }

  function bound(store: Store) {
    setDiscovery((previous) => ({ stores: [...(previous?.stores ?? []).filter((v) => v.id !== store.id), store] }));
    setMessage(t("centralStorage.boundHere"));
  }

  function prepare(target: HTMLElement) {
    ask({ title: t(discovery?.draft ? "centralStorage.resumeStore" : "centralStorage.prepareStore"),
      target, name: true, children: breadcrumb, secretResult: true,
      action: async ({ password, name }, valid) => {
        const result = await security(connection, { op: "prepare", parent, password, name });
        if (!valid()) return;
        if (discovery?.draft && discovery.draft.id !== result.id) throw "IDENTITY_CHANGED";
        setDiscovery({ stores: [], draft: { id: result.id } });
        show(result, target, breadcrumb + " · " + result.id, true);
      } });
  }

  function create() {
    if (!recovery?.creating) return;
    const { id, target, label } = recovery;
    close();
    ask({ title: t("centralStorage.createStore"), target, children: label,
      action: async ({ password }, valid) => {
        const store = await security(connection, { op: "create", id, password });
        if (valid()) bound(store);
      } });
  }

  function restore(id: string, file: boolean, target: HTMLElement) {
    ask({ target, title: t(file ? "centralStorage.restoreBackup" : "centralStorage.restoreCode"),
      children: breadcrumb + " · " + id, name: true, code: !file, backup: file ? "open" : undefined,
      action: async ({ name, password, code, passphrase }, valid) => {
        const fields = { id, parent, name, password };
        const result = file
          ? await security(connection, { op: "recoverFile", ...fields, passphrase })
          : await security(connection, { op: "recover", ...fields, code });
        if (valid()) bound(result);
      } });
  }

  function backup(id: string) {
    return <Button data-testid="storage-security-export" disabled={disabled}
      onClick={(e) => ask({ title: t("centralStorage.exportBackup"), target: e.currentTarget, backup: "export", children: id,
        action: async ({ password, passphrase }, valid) => {
          const result = await security(connection, { op: "export", id, password, passphrase });
          if (!result.verified) throw "INTEGRITY";
          if (valid()) setMessage(t("centralStorage.exportedBackup"));
        } })}>{t("centralStorage.exportBackup")}</Button>;
  }

  const known = discovery?.stores ?? [];
  const offline = [...new Set([
    ...stores.filter((store) => store.bound).map((store) => store.id),
    ...bindings.map((item) => item.managed),
  ])]
    .filter((id): id is string => !!id && !known.some((store) => store.id === id));

  return <div className="space-y-3 rounded border border-[var(--taomni-card-border)] p-3">
    <p className="break-all" data-testid="storage-security-path">{breadcrumb}</p>
    <p className="text-[var(--taomni-text-muted)]">{t("centralStorage.securityHint")}</p>
    {project && <p>{t("centralStorage.sharedScope")} {t("centralStorage.encrypted")}</p>}
    <div className="flex flex-wrap gap-2">
      {registered && <Button data-testid="storage-security-discover" disabled={disabled} onClick={discover}>
        {t("centralStorage.discoverStores")}
      </Button>}
      {!project && <Button data-testid="storage-security-inspect" disabled={disabled} onClick={(e) => ask({
        title: t("centralStorage.inspectBackup"), target: e.currentTarget, backup: "open",
        action: async ({ password, passphrase }, valid) => {
          const result = await security(connection, { op: "inspectFile", password, passphrase });
          if (valid()) setMessage([t("centralStorage.validBackup"), result.id, t("centralStorage.generation"), result.generation].join(" · "));
        },
      })}>{t("centralStorage.inspectBackup")}</Button>}
    </div>
    {error && !prompt && <p role="alert" className="text-ui-danger">{error}</p>}
    {message && <p data-testid="storage-security-result" role="status" className="break-all">{message}</p>}
    {!joining && discovery && !known.length && <Button disabled={disabled} data-testid="storage-security-prepare"
      onClick={(e) => prepare(e.currentTarget)}>{t(discovery.draft ? "centralStorage.resumeStore" : "centralStorage.prepareStore")}</Button>}
    {known.length > 1 && <p className="text-ui-warning">{t("centralStorage.multipleStores")}</p>}
    {known.map((store) => <section key={store.id + store.bound} className="space-y-2 border-t border-[var(--taomni-card-border)] pt-2" data-testid="storage-security-store">
      <p className="break-all"><strong>{store.id}</strong> · {store.folder} · {t("centralStorage.generation")} {store.generation}</p>
      <DevicePairing {...{ store, connection, parent, disabled, run }} refresh={discover} />
      {store.bound ? <>
        {project ? <p>{t("centralStorage.managedDone")}</p> :
          <div className="flex flex-wrap gap-2">{reveal(store.id, "store", store.id)}{backup(store.id)}</div>}
        <ManagedCatalog {...{ project, joining, store, connection, disabled, run, ask, datasets, select, preview, spaces }}
          detached={() => {
            setDiscovery(undefined);
            setMessage(t("centralStorage.detachedHere"));
          }} />
      </> : <>
        <p className="text-[var(--taomni-text-muted)]">{t("centralStorage.noRecovery")}</p>
        <div className="flex flex-wrap gap-2">
          <Button data-testid="storage-security-recover" disabled={disabled} onClick={(e) => restore(store.id, false, e.currentTarget)}>{t("centralStorage.restoreCode")}</Button>
          <Button data-testid="storage-security-recover-file" disabled={disabled} onClick={(e) => restore(store.id, true, e.currentTarget)}>{t("centralStorage.restoreBackup")}</Button>
        </div>
      </>}
    </section>)}
    {project && stores.filter((s) => s.bound && offline.includes(s.id)).map((s) =>
      <div key={s.id} className="space-y-1 break-all">
        <strong>{t("centralStorage.sharedName")} · {s.folder} · {s.id}</strong>
        <ManagedCatalog {...{ project, joining, connection, disabled, run, ask, datasets, select, preview, spaces }}
          store={{ ...s, devices: [] }} detached={() => setDiscovery(undefined)} />
      </div>)}
    {!project && offline.map((id) => <div key={id} className="flex flex-wrap items-center gap-2">
      <span className="break-all">{t("centralStorage.localKeys")} · {id}</span>{reveal(id, "store", id)}{backup(id)}
    </div>)}
    {prompt && <SecurityDialog {...prompt} submitLabel={prompt.submitLabel ?? prompt.title}
      busy={working} error={error} onSubmit={submit} returnFocus={prompt.target}
      onCancel={() => { setPrompt(undefined); setError(""); }} />}
    {recovery && <RecoveryDialog recovery={recovery} close={close} create={create} />}
  </div>;
}
