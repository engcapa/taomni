import { AppProxyPortField } from "./AppProxyPortField";
import {proxyChoices,stageProxyPassword,discardProxyPassword,testOwnedProxy,saveOwnedProxySession} from "../../lib/ipc/proxyEditor";
import { useEffect, useId, useRef, useState } from "react";
import { browserAppProxyPreflight } from "../../lib/ipc/browser";
import { requestLeaveConfirmation } from "../../lib/browser/closeCoordinator";
import { Network, Loader2 } from "lucide-react";
import { getLocale, useT } from "../../lib/i18n";
import {
  type AppProxyConfig,
  getAppProxyConfig,
  saveAppProxyConfig,
  getSession,
  listSessions,
  saveSession,
  testProxyConnection,
  vaultStatus,
  vaultPut,
  vaultDelete,
  VAULT_LOCKED_EVENT,
} from "../../lib/ipc";

const DEFAULT_CFG: AppProxyConfig = {
  enabled: false,
  mode: "manual",
  session_id: "",
  kind: "http",
  host: "",
  port: 3128,
  username: "",
  password_ref: "",
};

const KIND_OPTIONS = [
  { value: "http", label: "HTTP CONNECT" },
  { value: "socks5", label: "SOCKS 5" },
] as const;

interface ProxySessionOption {
  id: string;
  name: string;
  host: string;
  port: number;
}

/**
 * Application-level outbound proxy settings. A single global proxy the app
 * routes its own traffic through (currently: update checks/downloads). Either
 * references a saved Proxy session or carries manual fields. The manual
 * password is stored in the vault — only a `vault:<id>` ref is persisted.
 */
interface Props {
  /** Reuse the Settings editor without reading/writing the application proxy. */
  value?: AppProxyConfig;
  onDraft?: (config: AppProxyConfig) => void;
  onSave?: (config: AppProxyConfig) => Promise<void>;
  testHost?: string;
  passwordKind?: string;
  passwordLabel?: string;
  /** Optional test ids for the connection test button and its status. */
  testButtonTestId?: string;
  testLabel?: string;
  /** Optional test id prefix for the embedded fields (UI contract cases). */
  testIdPrefix?: string;
  /** Reports the latest test/save feedback so host surfaces can show it in their own layer. */
  /** Report only the presence of local, unstored input. Never propagate its contents. */
  onPendingPassword?: (pending: boolean) => void;
  onMessage?: (message: { ok: boolean; text: string } | null) => void;
}
export function AppProxyPanel({ value, onDraft, onSave, testHost = "www.google.com",
  passwordKind = "app_proxy_password", passwordLabel = "Application Proxy Password",
  testButtonTestId, testLabel, testIdPrefix, onMessage, onPendingPassword }: Props = {}) {
  const fieldGroup = useId();
  const embedded = !!(onDraft || onSave);
  const t = useT();
  const zh = getLocale() === "zh-CN";
  const [cfg, setCfg] = useState<AppProxyConfig | null>(value ?? null);
  const [proxySessions, setProxySessions] = useState<ProxySessionOption[]>([]);
  const [password, setPasswordValue] = useState("");
  const setPassword = (text: string) => {
    setPasswordValue(text);
    onPendingPassword?.(text.length > 0);
  };
  const [testing, setTesting] = useState(false);
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const cfgRef = useRef<AppProxyConfig | null>(cfg);
  cfgRef.current = cfg;
  const committedRef = useRef<AppProxyConfig | null>(value ?? null);
  // A successful local write rotates the server token even for an unrelated
  // field. Only replacement authority, not a normal save, invalidates local typing.
  const [portEpoch, setPortEpoch] = useState(0);
  const pendingPatchRef = useRef<Partial<AppProxyConfig>>({});
  const persistSeq = useRef(0);
  const persistQueue = useRef<Promise<boolean>>(Promise.resolve(true));
  const lastPersistErrorRef = useRef<string | null>(null);
  const createdSessionRef = useRef<{ signature: string; id: string; saved: boolean } | null>(null);
  const persistedPasswordInputRef = useRef<{ ref: string; kind: string } | null>(null);
  const onMessageRef = useRef(onMessage);
  onMessageRef.current = onMessage;
  useEffect(() => {
    onMessageRef.current?.(msg);
  }, [msg]);

  useEffect(() => {
    let live=true;
    if(!embedded)getAppProxyConfig().then(c=>{if(live){committedRef.current=c;setCfg(c)}}).catch(()=>{if(live)setMsg({ok:false,text:zh?"无法读取代理设置":"Could not read proxy settings"})});
    return ()=>{live=false};
  }, []);
  useEffect(()=>{
    let live=true;if(!cfg)return;
    const options=cfg.projectionVersion===1?(cfg.editId?proxyChoices(cfg):Promise.resolve([])):listSessions().then(all=>all.filter(s=>s.session_type==="Proxy").map(s=>({id:s.id,name:s.name,host:s.host,port:s.port})));
    options.then(rows=>{if(live)setProxySessions(rows)}).catch(()=>{if(live)setProxySessions([])});
    return ()=>{live=false};
  },[Boolean(cfg),cfg?.editId,cfg?.projectionVersion]);

  useEffect(() => { if (value) { committedRef.current = value; setCfg(value); } }, [value]);

  if (!cfg) {
    return <div role={msg?"alert":"status"} className="text-ui-body text-[var(--taomni-text-muted)]">{msg?.text??t("aiSettings.loading")}</div>;
  }

  // Persist a change. Every field except the password is non-secret, so we
  // auto-save it; rapid edits are serialized and stale results are discarded.
  // `committedRef` only advances after a successful save, so failed, skipped or
  // cancelled optimistic edits can never become the baseline for a later patch.
  const persist = (patch: Partial<AppProxyConfig>): Promise<boolean> => {
    const previousUi = cfgRef.current ?? committedRef.current ?? DEFAULT_CFG;
    if(previousUi.projectionVersion===1){
      if(!previousUi.editId){setMsg({ok:false,text:zh?"解锁保险库并在主窗口编辑":"Unlock the vault and edit in the main window"});return Promise.resolve(false)}
      if("username" in patch)patch={...patch,usernameChange:patch.username};
      if("session_id" in patch)patch={...patch,sessionChange:patch.session_id};
      if("password_ref" in patch)patch={...patch,passwordChange:patch.password_ref};
    }
    const nextUi = { ...previousUi, ...patch };
    const seq = ++persistSeq.current;
    if (onDraft) {
      // Browser settings owns the draft. Submit and Cancel must see edits
      // synchronously, including a click in the same event turn.
      committedRef.current = nextUi;
      cfgRef.current = nextUi;
      setCfg(nextUi);
      onDraft(nextUi);
      return Promise.resolve(true);
    }
    // Clear the previous observation at edit time. A save resolving after a
    // later explicit Test must not erase the newer result for these same fields.
    setMsg(null);
    pendingPatchRef.current = { ...pendingPatchRef.current, ...patch };
    cfgRef.current = nextUi;
    setCfg(nextUi);
    const rollbackIfLatest = (errorText?: string) => {
      if (seq !== persistSeq.current) return;
      lastPersistErrorRef.current = errorText ?? null;
      const committed = committedRef.current ?? DEFAULT_CFG;
      pendingPatchRef.current = {};
      cfgRef.current = committed;
      setCfg(committed);
    };
    const task = persistQueue.current.then(async () => {
      if (seq !== persistSeq.current) return false;
      const committed = committedRef.current ?? DEFAULT_CFG;
      const patch = pendingPatchRef.current;
      let next = { ...committed, ...patch };
      pendingPatchRef.current = {};
      const settle = () => {
        committedRef.current = next;
        if (seq === persistSeq.current) {
          cfgRef.current = next;
          setCfg(next);
        }
        return true;
      };
      if (JSON.stringify(committed) === JSON.stringify(next)) return settle();
      try {
        if (onSave) {
          await onSave(next);
          return settle();
        }
        let approvalToken: string | undefined;
        const requirement = await browserAppProxyPreflight(next, committed);
        if (seq !== persistSeq.current) {
          // A later field arrived while validating this candidate. Recheck
          // the combined edit once, preserving newer values for the same key.
          pendingPatchRef.current = { ...patch, ...pendingPatchRef.current };
          return false;
        }
        if (requirement?.token) approvalToken = requirement.token;
        const hasImpact = Boolean(
          requirement && (
            (requirement.items?.length ?? 0) > 0
            || (requirement.rebuildViews?.length ?? 0) > 0
            || requirement.state === "unknown"
          ),
        );
        if (requirement && hasImpact) {
          const confirmed = await requestLeaveConfirmation({
            intent: "switch",
            leave: requirement.items,
            platformLeaveSupported: requirement.platformLeaveSupported,
            generic: requirement.state === "unknown",
            reloadCount: requirement.rebuildViews.length,
          });
          if (seq !== persistSeq.current) return false;
          if (!confirmed) {
            rollbackIfLatest(zh ? "已取消更改代理" : "Proxy change was cancelled.");
            return false;
          }
          const recheck = await browserAppProxyPreflight(next, committed);
          if (seq !== persistSeq.current) return false;
          if (
            (recheck?.token ?? null) !== (requirement.token ?? null)
            || (recheck?.rebuildViews ?? []).join(",") !== (requirement.rebuildViews ?? []).join(",")
          ) {
            throw new Error(zh ? "页面已变化，请重新确认代理更改。" : "Pages changed. Retry to apply the proxy change.");
          }
        }
        const saved=await saveAppProxyConfig(next, approvalToken);if(saved)next=saved;
        window.dispatchEvent(new Event("taomni:app-proxy-saved"));
        return settle();
      } catch (error) {
        const stale = (error as {detailId?: string})?.detailId === "proxy-preflight-stale" || (String(error).includes("proxy-preflight-stale")||String(error).includes("proxy-editor-stale"));
        if (stale && !embedded) {
          setPortEpoch(n => n + 1);
          committedRef.current = await getAppProxyConfig().catch(() => committed);
        }
        const message = stale
          ? (zh ? "代理配置或页面已变化，请检查后重试。" : "The proxy or pages changed. Check the settings and retry.")
          : String(error);
        rollbackIfLatest(message);
        if (seq === persistSeq.current) setMsg({ ok: false, text: message });
        return false;
      }
    });
    persistQueue.current = task.catch(() => false);
    return task;
  };

  // Release only an unclaimed reference created by this attempt. With an
  // ambiguous app write, read back before removing anything from the vault.
  const savePasswordRef = async (plain: string) => {
    if(cfg.projectionVersion===1){
      const change=await stageProxyPassword(cfg,plain);
      if(await persist({password_ref:change}))return change;
      await discardProxyPassword(cfg,change).catch(()=>undefined);return null;
    }
    const res = await vaultPut(passwordKind, passwordLabel, plain);
    if (await persist({ password_ref: res.reference })) return res.reference;
    const owner = embedded ? committedRef.current : await getAppProxyConfig().catch(() => null);
    if (owner && owner.password_ref !== res.reference) {
      const id = res.id ?? res.reference.slice("vault:".length);
      await vaultDelete(id);
    }
    return null;
  };

  // Store the manual password in the vault and keep only the ref. The vault
  // must be unlocked — we never write the secret to proxy.json in the clear.
  const storePassword = async () => {
    if (!password) return;
    setBusy(true);
    setMsg(null);
    try {
      const status = await vaultStatus().catch(() => null);
      if (!status || status.state !== "unlocked") {
        window.dispatchEvent(
          new CustomEvent(VAULT_LOCKED_EVENT, { detail: { reason: t("settings.appProxyVaultLocked") } }),
        );
        setMsg({ ok: false, text: t("settings.appProxyVaultLocked") });
        return;
      }
      if (!await savePasswordRef(password)) return;
      setPassword("");
      setMsg({ ok: true, text: t("settings.appProxySaved") });
    } catch (e) {
      setMsg({ ok: false, text: String(e) });
    } finally {
      setBusy(false);
    }
  };

  const clearPassword = async () => {
    if (await persist({ password_ref: "" })) setPassword("");
  };

  // Resolve the proxy params to test, for the active mode. The backend
  // `test_proxy_connection` command resolves any `vault:<id>` password ref.
  const resolveTestParams = async (): Promise<{
    kind: string;
    host: string;
    port: number;
    user: string;
    pass: string;
  } | null> => {
    if (cfg.mode === "session") {
      if (!cfg.session_id) return null;
      const s = await getSession(cfg.session_id);
      let opts: Record<string, unknown> = {};
      try {
        opts = JSON.parse(s.options_json) as Record<string, unknown>;
      } catch {
        opts = {};
      }
      return {
        kind: typeof opts.proxyKind === "string" ? opts.proxyKind : "http",
        host: s.host,
        port: s.port,
        user: s.username ?? "",
        pass: typeof opts.passwordRef === "string" ? opts.passwordRef : "",
      };
    }
    return {
      kind: cfg.kind,
      host: cfg.host.trim(),
      port: cfg.port || 3128,
      user: cfg.username.trim(),
      pass: password || cfg.password_ref,
    };
  };

  const handleTest = async () => {
    setTesting(true);
    setMsg(null);
    try {
      if(cfg.projectionVersion===1){
        let change:string|undefined;
        try{if(password)change=await stageProxyPassword(cfg,password);const text=await testOwnedProxy(change?{...cfg,passwordChange:change}:cfg);setMsg({ok:true,text});}finally{if(change)await discardProxyPassword(cfg,change).catch(()=>undefined)}
        return;
      }
      const p = await resolveTestParams();
      if (!p || !p.host) {
        setMsg({ ok: false, text: t("settings.appProxyHostRequired") });
        return;
      }
      const text = await testProxyConnection(p.kind, p.host, p.port, p.user, p.pass, testHost, 443);
      setMsg({ ok: true, text });
    } catch (e) {
      setMsg({ ok: false, text: String(e) });
    } finally {
      setTesting(false);
    }
  };
  // Persist the manual entry as a reusable Proxy session. The password (if
  // any) is stored in the vault and referenced from the session options.
  const handleSaveAsSession = async () => {
    if (!cfg.host.trim()) {
      setMsg({ ok: false, text: t("settings.appProxyHostRequired") });
      return;
    }
    setBusy(true);
    setMsg(null);
    try {
      if(cfg.projectionVersion===1){
        let current=cfg;
        if(password && !(persistedPasswordInputRef.current?.kind===passwordKind && persistedPasswordInputRef.current.ref===cfg.editId)){
          const change=await savePasswordRef(password);if(!change)return;current=cfgRef.current??cfg;
          persistedPasswordInputRef.current={kind:passwordKind,ref:current.editId!};
        }
        const signature=JSON.stringify([current.editId,current.kind,current.host,current.port,current.usernameChange,current.passwordChange]);
        let saved=createdSessionRef.current;
        if(!saved?.saved || saved.signature!==signature){
          const choice=await saveOwnedProxySession(current);
          saved=createdSessionRef.current={signature,id:choice,saved:true};
          try{setProxySessions(await proxyChoices(current))}catch{/* Main operation already persisted. */}
        }
        lastPersistErrorRef.current=null;
        if(!await persist({mode:"session",session_id:saved.id})){
          setMsg({ok:false,text:zh?"代理会话已保存，切换尚未完成。请重试。":"Proxy session saved, but switching the proxy did not complete. Retry to apply it."});return;
        }
        createdSessionRef.current=null;persistedPasswordInputRef.current=null;setPassword("");setMsg({ok:true,text:t("settings.appProxySessionSaved")});return;
      }
      // Step 1: store/resolve the password reference and persist it. If this
      // step fails or is cancelled, stop before creating an orphan session.
      let passwordRef = cfg.password_ref;
      if (password) {
        const alreadyPersisted = persistedPasswordInputRef.current;
        if (
          alreadyPersisted
          && alreadyPersisted.kind === passwordKind
          && cfg.password_ref === alreadyPersisted.ref
        ) {
          passwordRef = alreadyPersisted.ref;
        } else {
          const status = await vaultStatus().catch(() => null);
          if (!status || status.state !== "unlocked") {
            window.dispatchEvent(
              new CustomEvent(VAULT_LOCKED_EVENT, { detail: { reason: t("settings.appProxyVaultLocked") } }),
            );
            setMsg({ ok: false, text: t("settings.appProxyVaultLocked") });
            return;
          }
          const saved = await savePasswordRef(password);
          if (!saved) return;
          passwordRef = saved;
          persistedPasswordInputRef.current = { ref: passwordRef, kind: passwordKind };
        }
      }
      // Step 2: create the reusable Proxy session (retry reuses the same one).
      const now = Math.floor(Date.now() / 1000);
      const kind = cfg.kind === "socks5" ? "socks5" : "http";
      const port = cfg.port || 3128;
      const host = cfg.host.trim();
      const username = cfg.username.trim();
      const signature = JSON.stringify([kind, host, port, username, passwordRef]);
      if (createdSessionRef.current?.signature !== signature) {
        createdSessionRef.current = { signature, id: crypto.randomUUID(), saved: false };
      }
      const session = createdSessionRef.current;
      const id = session.id;
      // The database upserts by id. A failed or uncertain insert must be
      // retried with that same id before enabling the session.
      if (!session.saved) {
        try {
          await saveSession({
            id,
            name: `${kind === "http" ? "HTTP" : "SOCKS5"} ${host}:${port}`,
            session_type: "Proxy",
            group_path: null,
            host,
            port,
            username: username || null,
            auth_method: username ? "Password" : "None",
            options_json: JSON.stringify({ proxyKind: kind, testUrl: `${testHost}:443`, passwordRef }),
            created_at: now,
            updated_at: now,
            last_connected_at: null,
            sort_order: 0,
          });
          session.saved = true;
        } catch (e) {
          const message = zh ? "代理会话创建失败，请重试。" : "Could not create the proxy session. Retry.";
          setMsg({ ok: false, text: message + " " + String(e) });
          return;
        }
        try {
          const all = await listSessions();
          setProxySessions(
            all
              .filter((s) => s.session_type === "Proxy")
              .map((s) => ({ id: s.id, name: s.name, host: s.host, port: s.port })),
          );
        } catch {
          /* session list refresh is best effort */
        }
      }
      // Step 3: switch the app proxy to the saved session.
      lastPersistErrorRef.current = null;
      if (!(await persist({ mode: "session", session_id: id }))) {
        const detail = lastPersistErrorRef.current ? ` (${lastPersistErrorRef.current})` : "";
        setMsg({
          ok: false,
          text: zh
            ? `代理会话已保存，${embedded ? "当前" : "应用"}代理尚未切换${detail}。请重试。`
            : `Proxy session saved, but switching the ${embedded ? "current" : "application"} proxy did not complete${detail}. Retry to apply it.`,
        });
        return;
      }
      createdSessionRef.current = null;
      persistedPasswordInputRef.current = null;
      setPassword("");
      setMsg({ ok: true, text: t("settings.appProxySessionSaved") });
    } catch (e) {
      setMsg({ ok: false, text: String(e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="space-y-3">
      {!embedded && <div>
        <div className="text-ui-body font-semibold flex items-center gap-2">
          <Network className="w-4 h-4 text-[var(--taomni-accent)]" />
          {t("settings.appProxyTitle")}
        </div>
        <div className="text-ui-small text-[var(--taomni-text-muted)]">{t("settings.appProxySubtitle")}</div>
      </div>}

      {/* Enable toggle */}
      {!embedded && <button
        type="button" role="switch" data-testid="app-proxy-enabled"
        aria-checked={cfg.enabled} aria-label={t("settings.appProxyEnable")}
        className={`flex w-full items-center gap-3 rounded border p-3 text-left cursor-pointer transition-colors ${
          cfg.enabled
            ? "border-[var(--taomni-accent)]/40 bg-[var(--taomni-accent)]/5"
            : "border-[var(--taomni-divider)] bg-[var(--taomni-bg)]"
        }`}
        onClick={() => persist({ enabled: !cfg.enabled })}
      >
        <span className="flex-1">
          <span className="block text-ui-body font-semibold">{t("settings.appProxyEnable")}</span>
          <span className="block text-ui-small text-[var(--taomni-text-muted)]">{t("settings.appProxyEnableDesc")}</span>
        </span>
        <span aria-hidden="true" className={`w-9 h-5 rounded-full transition-colors relative ${cfg.enabled ? "bg-[var(--taomni-accent)]" : "bg-[var(--taomni-divider)]"}`}>
          <span aria-hidden="true" className={`absolute top-0.5 w-4 h-4 rounded-full bg-white transition-transform ${cfg.enabled ? "translate-x-4" : "translate-x-0.5"}`} />
        </span>
      </button>}

      {(embedded || cfg.enabled) && (
        <>
          {/* Source mode */}
          <div className="flex gap-4">
            {(["session", "manual"] as const).map((m) => (
              <label key={m} className="flex items-center gap-2 cursor-pointer">
                <input
                  type="radio"
                  data-testid={testIdPrefix ? `${testIdPrefix}-mode-${m}` : undefined}
                  name={`${fieldGroup}-mode`}
                  checked={cfg.mode === m}
                  onChange={() => persist({ mode: m })}
                  className="accent-[var(--taomni-accent)]"
                />
                <span className="text-ui-body">
                  {m === "session" ? t("settings.appProxyModeSession") : t("settings.appProxyModeManual")}
                </span>
              </label>
            ))}
          </div>
          {/* Session mode: pick a saved Proxy session */}
          {cfg.mode === "session" &&
            (proxySessions.length > 0 || cfg.hasSession ? (
              <div>
                <div className="text-ui-small text-[var(--taomni-text-muted)] mb-1">{t("settings.appProxySessionSelect")}</div>
                <select
                  data-testid={testIdPrefix ? `${testIdPrefix}-session` : undefined}
                  className="taomni-input h-8 w-full text-ui-body"
                  value={cfg.sessionChange??(cfg.hasSession?"__kept__":cfg.session_id)}
                  onChange={(e) => persist({ session_id: e.target.value })}
                >
                  <option value="">{t("settings.appProxySessionPlaceholder")}</option>
                  {cfg.hasSession&&!cfg.sessionChange&&<option value="__kept__">{zh?"已配置的代理会话":"Current configured proxy session"}</option>}
                {proxySessions.map((s) => (
                    <option key={s.id} value={s.id}>
                      {s.name} ({s.host}:{s.port})
                    </option>
                  ))}
                </select>
              </div>
            ) : (
              <div className="text-ui-small text-[var(--taomni-text-muted)]">{t("settings.appProxySessionNone")}</div>
            ))}

          {/* Manual mode: enter fields directly */}
          {cfg.mode === "manual" && (
            <div className="space-y-2">
              <div className="flex gap-4">
                {KIND_OPTIONS.map(({ value, label }) => (
                  <label key={value} className="flex items-center gap-2 cursor-pointer">
                    <input
                      type="radio"
                      data-testid={testIdPrefix ? `${testIdPrefix}-kind-${value}` : undefined}
                      name={`${fieldGroup}-kind`}
                      checked={cfg.kind === value}
                      onChange={() => persist({ kind: value })}
                      className="accent-[var(--taomni-accent)]"
                    />
                    <span className="text-ui-body">{label}</span>
                  </label>
                ))}
              </div>
              <div className="flex gap-2">
                <input
                  type="text"
                  data-testid={testIdPrefix ? `${testIdPrefix}-host` : undefined}
                  className="taomni-input h-7 flex-1 text-ui-body"
                  aria-label={t("settings.appProxyHost")}
                  placeholder={t("settings.appProxyHost")}
                  value={cfg.host}
                  onChange={(e) => persist({ host: e.target.value })}
                />
                <AppProxyPortField key={`${embedded}:${value?.editId ?? ""}:${portEpoch}`} embedded={embedded}
                  port={cfg.port} testId={testIdPrefix ? `${testIdPrefix}-port` : undefined}
                  persist={(port) => persist({ port })} />
              </div>
              <input
                type="text"
                data-testid={testIdPrefix ? `${testIdPrefix}-username` : undefined}
                className="taomni-input h-7 w-full text-ui-body"
                aria-label={t("settings.appProxyUsername")}
                placeholder={cfg.hasUsername?(zh?"已配置 · 在此输入以替换":"Configured · type to replace"):t("settings.appProxyUsername")} value={cfg.username}
                onChange={(e) => persist({ username: e.target.value })}
              />
              {cfg.projectionVersion===1&&(cfg.hasPassword||cfg.hasUsername)&&<p data-testid="proxy-credential-status" data-has-password={Boolean(cfg.hasPassword)} data-has-username={Boolean(cfg.hasUsername)} className="text-ui-small text-[var(--taomni-text-muted)]">{zh?"已配置凭据，不显示原值。更改地址、端口、类型或用户名不会把旧密码发送到新目标。":"Credentials are configured and hidden. Changing the endpoint or username will not send the previous password to the new destination."}</p>}
              {/* Password (vault-backed). Only a vault ref is persisted. */}
              <div className="flex gap-2">
                <input
                  type="password"
                  data-testid={testIdPrefix ? `${testIdPrefix}-password` : undefined}
                  className="taomni-input h-7 flex-1 text-ui-body"
                  placeholder={(cfg.hasPassword||cfg.password_ref) ? t("settings.appProxyPasswordStored") : t("settings.appProxyPassword")}
                  value={password}
                  disabled={busy}
                  onChange={(e) => {
                    persistedPasswordInputRef.current = null;createdSessionRef.current=null;
                    setPassword(e.target.value);
                  }}
                />
                <button
                  type="button"
                  data-testid={testIdPrefix ? `${testIdPrefix}-password-store` : undefined}
                  className="taomni-btn h-7 px-2 text-ui-small shrink-0"
                  onClick={storePassword}
                  disabled={busy || !password}
                >
                  {t("settings.appProxyPasswordStore")}
                </button>
                {(cfg.hasPassword||cfg.password_ref) && (
                  <button
                    type="button"
                    data-testid={testIdPrefix ? `${testIdPrefix}-password-clear` : undefined}
                    className="taomni-btn h-7 px-2 text-ui-small shrink-0"
                    onClick={clearPassword}
                    disabled={busy}
                  >
                    {t("settings.appProxyPasswordClear")}
                  </button>
                )}
              </div>
              <button
                type="button"
                data-testid={testIdPrefix ? `${testIdPrefix}-save-as-session` : undefined}
                className="taomni-btn h-7 px-2.5 text-ui-small inline-flex items-center gap-1"
                onClick={handleSaveAsSession}
                disabled={busy}
              >
                {busy ? <Loader2 className="w-3 h-3 animate-spin" /> : null}
                {t("settings.appProxySaveAsSession")}
              </button>
            </div>
          )}
          <div className="flex items-center flex-wrap gap-2 gap-y-1">
            <button
              type="button"
              data-testid={testButtonTestId}
              className="taomni-btn h-7 px-2.5 text-ui-small inline-flex items-center gap-1"
              onClick={handleTest}
              disabled={testing || busy}
            >
              {testing ? <Loader2 className="w-3 h-3 animate-spin" /> : null}
              {testing ? t("sessionEditor2.proxyTestTesting") : testLabel ?? t("settings.appProxyTest")}
            </button>
            {msg && (
              <span role={msg.ok ? "status" : "alert"} className={`text-ui-small break-all max-w-full ${msg.ok ? "text-ui-success" : "text-ui-danger"}`}>{msg.text}</span>
            )}
          </div>
          {!embedded && <div className="text-ui-caption text-[var(--taomni-text-muted)]">{t("settings.appProxyUpdaterNote")}</div>}
        </>
      )}
    </div>
  );
}
