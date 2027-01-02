import { CopyErrorDetails } from "../ui/Toast";
import { useAppProxyWriteReceipt } from "./useAppProxyWriteReceipt";
import { AppProxyHostField } from "./AppProxyHostField";
import { reasonFor, messageKeys, type ProxyFeedback } from "./appProxyFeedback";
import { AppProxyUsernameField } from "./AppProxyUsernameField";
import { AppProxyPortField } from "./AppProxyPortField";
import * as applicationEditor from "../../lib/ipc/proxyEditor";
import { saveOwnedProxySession } from "../../lib/ipc/proxyEditor";
import { useEffect, useId, useRef, useState } from "react";
import { isApplicationEditor, saveApplicationEdit } from "./appProxyChange";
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
export type DraftProxyOperations = Pick<typeof applicationEditor, "proxyChoices" | "stageProxyPassword" |
  "discardProxyPassword" | "testOwnedProxy">;

interface Props {
  operations?: DraftProxyOperations;
  /** Reuse the Settings editor without reading/writing the application proxy. */
  value?: AppProxyConfig;
  onDraft?: (config: AppProxyConfig) => void;
  onSave?: (config: AppProxyConfig) => Promise<void>;
  /** Return control to the Settings read/retry UI when the replacement grant cannot be issued. */
  onEditorUnavailable?: (reason: "owner" | "read") => void;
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
  testButtonTestId, testLabel, testIdPrefix, onMessage, onPendingPassword, onEditorUnavailable, operations }: Props = {}) {
  const { proxyChoices, stageProxyPassword, discardProxyPassword, testOwnedProxy } = operations ?? applicationEditor;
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
  const [msg, setMsg] = useState<ProxyFeedback | null>(null);
  // A connection observation belongs to the exact edit visible when Test began.
  // An older successful field save must not erase a newer Test (and vice versa).
  const writeReceipt = useAppProxyWriteReceipt();
  const testGeneration = useRef(0);
  const editorLive = useRef(true);
  const invalidateTest = () => {
    testGeneration.current += 1;
    setMsg(current => current?.purpose === "test" ? null : current);
  };
  const invalidateFeedback = () => {
    testGeneration.current += 1;
    setMsg(null);
  };
  const cfgRef = useRef<AppProxyConfig | null>(cfg);
  cfgRef.current = cfg;
  const committedRef = useRef<AppProxyConfig | null>(value ?? null);
  // A successful local write rotates the server token even for an unrelated
  // field. Only replacement authority, not a normal save, invalidates local typing.
  const [endpointEpoch, setEndpointEpoch] = useState(0);
  const authorityEpoch = useRef(0);
  const [replacing, setReplacing] = useState(false);
  const currentOwner = () => editorLive.current && authorityEpoch.current === endpointEpoch;
  const currentEditor = (editor: AppProxyConfig) => currentOwner() && (!operations || editor === cfgRef.current) &&
    cfgRef.current?.area === editor.area && cfgRef.current?.editId === editor.editId;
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
    let live=true; editorLive.current=true;
    if(!embedded && !value)getAppProxyConfig().then(c=>{if(live){committedRef.current=c;setCfg(c)}}).catch(()=>{if(live)setMsg({ok:false,text:zh?"无法读取代理设置":"Could not read proxy settings"})});
    return () => {
      live = false; editorLive.current = false;
      // A still-pending write or test cannot be continued on
      // behalf of the old Settings owner. Core also checks the edit binding.
      persistSeq.current++;
      testGeneration.current++;
    };
  }, []);
  useEffect(()=>{
    let live=true;if(!cfg)return;
    const options=cfg.projectionVersion===1?(cfg.editId?proxyChoices(cfg):Promise.resolve([])):listSessions().then(all=>all.filter(s=>s.session_type==="Proxy").map(s=>({id:s.id,name:s.name,host:s.host,port:s.port})));
    options.then(rows=>{if(live)setProxySessions(rows)}).catch(()=>{if(live)setProxySessions([])});
    return ()=>{live=false};
  },[Boolean(cfg),cfg?.editId,cfg?.projectionVersion]);

  useEffect(() => {
    if (!value) return;
    if (JSON.stringify(value) !== JSON.stringify(cfgRef.current)) invalidateFeedback();
    committedRef.current = value;
    setCfg(value);
  }, [value]);
  useEffect(() => { invalidateFeedback(); }, [testHost]);

  if (!cfg) {
    return <div role={msg?"alert":"status"} className="text-ui-body text-[var(--taomni-text-muted)]">{msg?.text??t("aiSettings.loading")}</div>;
  }

  // Persist a change. Every field except the password is non-secret, so we
  // auto-save it; rapid edits are serialized and stale results are discarded.
  // `committedRef` only advances after a successful save, so failed, skipped or
  // cancelled optimistic edits can never become the baseline for a later patch.
  const persist = (patch: Partial<AppProxyConfig>): Promise<boolean> => {
    if (!currentOwner()) return Promise.resolve(false);
    const previousUi = cfgRef.current ?? committedRef.current ?? DEFAULT_CFG;
    if(previousUi.projectionVersion===1){
      if (!previousUi.editId) {
        invalidateFeedback();
        setMsg({ ok: false, reason: "unavailable", text: t("settings.appProxySaveUnavailable") });
        return Promise.resolve(false);
      }
      if("username" in patch)patch={...patch,usernameChange:patch.username};
      if("session_id" in patch)patch={...patch,sessionChange:patch.session_id};
      if("password_ref" in patch)patch={...patch,passwordChange:patch.password_ref};
    }
    if (operations && (["kind", "host", "port", "username", "mode"] as const)
        .some(key => key in patch && patch[key] !== previousUi[key])) {
      // A staged password belongs to the endpoint and username the user
      // saw when they staged it. Changing either requires a fresh entry.
      setPassword("");
      patch = { ...patch, passwordChange: "", password_ref: "", hasPassword: false };
    }
    const nextUi = { ...previousUi, ...patch };
    if (operations && previousUi.passwordChange && previousUi.passwordChange !== nextUi.passwordChange) {
      void discardProxyPassword(previousUi, previousUi.passwordChange).catch(() => undefined);
    }
    // A late save for the same draft must leave newer test feedback intact.
    if (JSON.stringify(previousUi) !== JSON.stringify(nextUi)) invalidateFeedback();
    const seq = ++persistSeq.current;
    if (onDraft) {
      // The embedding feature owns the draft. Submit and Cancel must see edits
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
    const writeTicket = embedded ? null : writeReceipt.begin();
    pendingPatchRef.current = { ...pendingPatchRef.current, ...patch };
    cfgRef.current = nextUi;
    setCfg(nextUi);
    const rollbackIfLatest = (errorText?: string) => {
      if (seq !== persistSeq.current) return;
      invalidateFeedback();
      writeReceipt.finish(writeTicket);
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
      const settle = (returned?: AppProxyConfig) => {
        committedRef.current = next;
        if (seq === persistSeq.current) {
          writeReceipt.finish(writeTicket, returned);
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
        // A previous save can rotate the grant while this task waits. A
        // staged password or saved session is valid for its original grant only.
        if ((patch.passwordChange || patch.sessionChange) && committed.editId !== previousUi.editId) {
          throw new Error("proxy-editor-stale");
        }
        const saved = await saveApplicationEdit(committed, next, saveAppProxyConfig);
        if (!editorLive.current) return false;
        next = saved;
        window.dispatchEvent(new Event("taomni:app-proxy-saved"));
        return settle(saved);
      } catch (error) {
        if (!editorLive.current) return false;
        const reason = reasonFor(error);
        const message = t("settings." + messageKeys[reason]);
        if (reason === "changed" && !embedded) {
          // A queued field, session or unstored password belongs to the
          // rejected editor. Never replay it against a replacement grant.
          authorityEpoch.current++;
          setReplacing(true);
          persistSeq.current++;
          pendingPatchRef.current = {};
          persistedPasswordInputRef.current = null;
          createdSessionRef.current = null;
          setPassword("");
          invalidateFeedback();
          writeReceipt.invalidate();
          const replacement = await getAppProxyConfig().catch(() => undefined);
          if (!editorLive.current) return false;
          setReplacing(false);
          setPassword("");
          const fresh = isApplicationEditor(replacement) ? replacement : null;
          committedRef.current = fresh;
          cfgRef.current = fresh;
          setCfg(fresh);
          setEndpointEpoch(authorityEpoch.current);
          if (!fresh) onEditorUnavailable?.(replacement ? "owner" : "read");
          lastPersistErrorRef.current = message;
          setMsg({ ok: false, text: message, reason });
          return false;
        }
        rollbackIfLatest(message);
        if (seq === persistSeq.current) setMsg({ ok: false, text: message, reason });
        return false;
      }
    });
    persistQueue.current = task.catch(() => false);
    return task;
  };

  // Release only an unclaimed reference created by this attempt. With an
  // ambiguous app write, read back before removing anything from the vault.
  const savePasswordRef = async (plain: string) => {
    if (!currentEditor(cfg)) return null;
    if (cfg.projectionVersion === 1) {
      const change = await stageProxyPassword(cfg, plain);
      if (currentEditor(cfg) && await persist({ password_ref: change })) return change;
      await discardProxyPassword(cfg, change).catch(() => undefined);
      return null;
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
    if (!password || !currentEditor(cfg)) return;
    setBusy(true);
    setMsg(null);
    try {
      const status = await vaultStatus().catch(() => null);
      if (!editorLive.current) return;
      if (!status || status.state !== "unlocked") {
        window.dispatchEvent(
          new CustomEvent(VAULT_LOCKED_EVENT, { detail: { reason: t("settings.appProxyVaultLocked") } }),
        );
        setMsg({ ok: false, text: t("settings.appProxyVaultLocked") });
        return;
      }
      if (!await savePasswordRef(password)) return;
      setPassword("");
      setMsg({ ok: true, text: operations
        ? (zh ? "密码已暂存。保存代理后生效。" : "Password staged. Save the proxy to apply it.")
        : t("settings.appProxySaved") });
    } catch (e) {
      if (!currentOwner()) return;
      setMsg({ ok: false, text: cfg.projectionVersion === 1
        ? t("settings." + messageKeys[reasonFor(e)]) : String(e) });
    } finally {
      setBusy(false);
    }
  };

  const clearPassword = async () => {
    if (await persist(operations ? { password_ref: "", hasPassword: false } : { password_ref: "" })) setPassword("");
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
    if (!currentEditor(cfg)) return;
    const generation = ++testGeneration.current;
    const publish = (ok: boolean, text: string) => {
      if (editorLive.current && generation === testGeneration.current) setMsg({ ok, text, purpose: "test" });
    };
    setTesting(true);
    setMsg(null);
    try {
      if(cfg.projectionVersion===1){
        let change:string|undefined;
        try {
          if (password) change = await stageProxyPassword(cfg, password);
          if (!editorLive.current || generation !== testGeneration.current) return;
          const text = await testOwnedProxy(change ? { ...cfg, passwordChange: change } : cfg);
          publish(true, text);
        } finally {
          if (change) await discardProxyPassword(cfg, change).catch(() => undefined);
        }
        return;
      }
      const p = await resolveTestParams();
      if (!editorLive.current || generation !== testGeneration.current) return;
      if (!p || !p.host) {
        publish(false, t("settings.appProxyHostRequired"));
        return;
      }
      const text = await testProxyConnection(p.kind, p.host, p.port, p.user, p.pass, testHost, 443);
      publish(true, text);
    } catch (e) {
      publish(false, cfg.projectionVersion === 1 ? t("settings.appProxyTestFailed") : String(e));
    } finally {
      setTesting(false);
    }
  };
  // Persist the manual entry as a reusable Proxy session. The password (if
  // any) is stored in the vault and referenced from the session options.
  const handleSaveAsSession = async () => {
    if (!currentEditor(cfg)) return;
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
          const change=await savePasswordRef(password);if(!change || !editorLive.current)return;current=cfgRef.current??cfg;
          persistedPasswordInputRef.current={kind:passwordKind,ref:current.editId!};
        }
        const signature=JSON.stringify([current.editId,current.kind,current.host,current.port,current.usernameChange,current.passwordChange]);
        let saved=createdSessionRef.current;
        if(!saved?.saved || saved.signature!==signature){
          const choice = await saveOwnedProxySession(current);
          if (!currentEditor(current)) return;
          saved = createdSessionRef.current = { signature, id: choice, saved: true };
          const choices = await proxyChoices(current).catch(() => null);
          if (!currentEditor(current)) return;
          if (choices) setProxySessions(choices);
        }
        lastPersistErrorRef.current=null;
        if (!await persist({ mode: "session", session_id: saved.id })) {
          if (!currentEditor(current)) return;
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
      if (!editorLive.current) return;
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
      if (!currentOwner()) return;
      setMsg({ ok: false, text: cfg.projectionVersion === 1
        ? t("settings." + messageKeys[reasonFor(e)]) : String(e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="space-y-3" inert={replacing} aria-busy={replacing || undefined} onChangeCapture={() => {
      invalidateTest();
      if (!embedded) writeReceipt.invalidate();
    }}>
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
                <AppProxyHostField key={`host:${embedded}:${value?.editId ?? ""}:${endpointEpoch}`} embedded={embedded}
                  host={cfg.host} testId={testIdPrefix ? `${testIdPrefix}-host` : undefined}
                  persist={host=>persist({host})} />
                <AppProxyPortField key={`${embedded}:${value?.editId ?? ""}:${endpointEpoch}`} embedded={embedded}
                  port={cfg.port} testId={testIdPrefix ? `${testIdPrefix}-port` : undefined}
                  persist={(port) => persist({ port })} />
              </div>
              <AppProxyUsernameField
                key={`username:${embedded}:${value?.editId ?? ""}:${endpointEpoch}`}
                testId={testIdPrefix ? `${testIdPrefix}-username` : undefined}
                embedded={embedded} username={cfg.username} configured={Boolean(cfg.hasUsername)}
                persist={username => currentOwner() ? persist({ username }) : Promise.resolve(false)} />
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
                    if (!currentOwner()) return;
                    persistedPasswordInputRef.current = null;
                    createdSessionRef.current = null;
                    invalidateFeedback();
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
                  {operations ? (zh ? "暂存密码" : "Stage password") : t("settings.appProxyPasswordStore")}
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
              {!operations && <button
                type="button"
                data-testid={testIdPrefix ? `${testIdPrefix}-save-as-session` : undefined}
                className="taomni-btn h-7 px-2.5 text-ui-small inline-flex items-center gap-1"
                onClick={handleSaveAsSession}
                disabled={busy}
              >
                {busy ? <Loader2 className="w-3 h-3 animate-spin" /> : null}
                {t("settings.appProxySaveAsSession")}
              </button>}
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
          </div>
          {!embedded && <div className="text-ui-caption text-[var(--taomni-text-muted)]">{t("settings.appProxyUpdaterNote")}</div>}
        </>
      )}
      {!embedded && !msg && writeReceipt.status && <div data-testid="app-proxy-write-status" role="status"
        data-state={writeReceipt.status.state}
        data-saved-port={writeReceipt.status.state === "saved" ? writeReceipt.status.port : undefined}
        className="text-ui-small text-[var(--taomni-text-muted)]">
        {t(writeReceipt.status.state === "saving" ? "settings.appProxyWriting" : "settings.appProxySaved")}
      </div>}
      {msg && <div data-testid={!embedded ? "app-proxy-feedback" : operations ? "bv2-bound-feedback" : undefined} data-reason={msg.reason} data-purpose={msg.purpose}
        role={msg.ok ? "status" : "alert"}
        className={`text-ui-small break-all max-w-full ${msg.ok ? "text-ui-success" : "text-ui-danger"}`}>
        {msg.text}
        {!embedded && cfg.projectionVersion === 1 && !msg.ok &&
          <CopyErrorDetails message={msg.text} />}
      </div>}
    </div>
  );
}
