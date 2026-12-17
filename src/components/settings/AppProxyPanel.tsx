import { useEffect, useId, useRef, useState } from "react";
import { browserAppProxyPreflight } from "../../lib/ipc/browser";
import { requestLeaveConfirmation } from "../../lib/browser/closeCoordinator";
import { Network, Loader2 } from "lucide-react";
import { useT } from "../../lib/i18n";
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
  onMessage?: (message: { ok: boolean; text: string } | null) => void;
}
export function AppProxyPanel({ value, onSave, testHost = "www.google.com",
  passwordKind = "app_proxy_password", passwordLabel = "Application Proxy Password",
  testButtonTestId, testLabel, testIdPrefix, onMessage }: Props = {}) {
  const fieldGroup = useId();
  const embedded = !!onSave;
  const t = useT();
  const [cfg, setCfg] = useState<AppProxyConfig | null>(value ?? null);
  const [proxySessions, setProxySessions] = useState<ProxySessionOption[]>([]);
  const [password, setPassword] = useState("");
  const [testing, setTesting] = useState(false);
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const cfgRef = useRef<AppProxyConfig | null>(cfg);
  cfgRef.current = cfg;
  const committedRef = useRef<AppProxyConfig | null>(value ?? null);
  const pendingPatchRef = useRef<Partial<AppProxyConfig>>({});
  const persistSeq = useRef(0);
  const persistQueue = useRef<Promise<boolean>>(Promise.resolve(true));
  const lastPersistErrorRef = useRef<string | null>(null);
  const createdSessionRef = useRef<{ signature: string; id: string } | null>(null);
  const persistedPasswordInputRef = useRef<{ plain: string; ref: string; kind: string } | null>(null);
  const onMessageRef = useRef(onMessage);
  onMessageRef.current = onMessage;
  useEffect(() => {
    onMessageRef.current?.(msg);
  }, [msg]);

  useEffect(() => {
    if (!embedded) getAppProxyConfig()
      .then((c) => { committedRef.current = c; setCfg(c); })
      .catch(() => { committedRef.current = DEFAULT_CFG; setCfg(DEFAULT_CFG); });
    listSessions()
      .then((all) =>
        setProxySessions(
          all
            .filter((s) => s.session_type === "Proxy")
            .map((s) => ({ id: s.id, name: s.name, host: s.host, port: s.port })),
        ),
      )
      .catch(() => {});
  }, []);

  useEffect(() => { if (value) { committedRef.current = value; setCfg(value); } }, [value]);

  if (!cfg) {
    return <div className="text-ui-body text-[var(--taomni-text-muted)]">{t("aiSettings.loading")}</div>;
  }

  // Persist a change. Every field except the password is non-secret, so we
  // auto-save it; rapid edits are serialized and stale results are discarded.
  // `committedRef` only advances after a successful save, so failed, skipped or
  // cancelled optimistic edits can never become the baseline for a later patch.
  const persist = (patch: Partial<AppProxyConfig>): Promise<boolean> => {
    const previousUi = cfgRef.current ?? committedRef.current ?? DEFAULT_CFG;
    const nextUi = { ...previousUi, ...patch };
    const seq = ++persistSeq.current;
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
    if (onSave) {
      return Promise.resolve(onSave(nextUi)).then(
        () => {
          committedRef.current = nextUi;
          if (seq === persistSeq.current) pendingPatchRef.current = {};
          return true;
        },
        (error) => {
          rollbackIfLatest(String(error));
          if (seq === persistSeq.current) setMsg({ ok: false, text: String(error) });
          return false;
        },
      );
    }
    const task = persistQueue.current.then(async () => {
      if (seq !== persistSeq.current) return false;
      const committed = committedRef.current ?? DEFAULT_CFG;
      const next = { ...committed, ...pendingPatchRef.current };
      pendingPatchRef.current = {};
      try {
        let approvalToken: string | undefined;
        if (JSON.stringify(committed) !== JSON.stringify(next)) {
          let requirement;
          try {
            requirement = await browserAppProxyPreflight(next);
          } catch (preflightError) {
            rollbackIfLatest(String(preflightError));
            if (seq === persistSeq.current) setMsg({ ok: false, text: String(preflightError) });
            return false;
          }
          if (seq !== persistSeq.current) return false;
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
              rollbackIfLatest("Proxy change was cancelled.");
              return false;
            }
            let recheck;
            try {
              recheck = await browserAppProxyPreflight(next);
            } catch (preflightError) {
              rollbackIfLatest(String(preflightError));
              if (seq === persistSeq.current) setMsg({ ok: false, text: String(preflightError) });
              return false;
            }
            if (seq !== persistSeq.current) return false;
            if (
              (recheck?.token ?? null) !== (requirement.token ?? null)
              || (recheck?.rebuildViews ?? []).join(",") !== (requirement.rebuildViews ?? []).join(",")
            ) {
              rollbackIfLatest("Pages changed while confirming; retry to apply the proxy change.");
              if (seq === persistSeq.current) setMsg({ ok: false, text: "Pages changed while confirming; retry to apply the proxy change." });
              return false;
            }
          }
        }
        await saveAppProxyConfig(next, approvalToken);
        committedRef.current = next;
        return true;
      } catch (error) {
        rollbackIfLatest(String(error));
        if (seq === persistSeq.current) setMsg({ ok: false, text: String(error) });
        return false;
      }
    });
    persistQueue.current = task.catch(() => false);
    return task;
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
      const res = await vaultPut(passwordKind, passwordLabel, password);
      const saved = await persist({ password_ref: res.reference });
      if (!saved) return;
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
      // Step 1: store/resolve the password reference and persist it. If this
      // step fails or is cancelled, stop before creating an orphan session.
      let passwordRef = cfg.password_ref;
      if (password) {
        const alreadyPersisted = persistedPasswordInputRef.current;
        if (
          alreadyPersisted
          && alreadyPersisted.plain === password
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
          const res = await vaultPut(passwordKind, passwordLabel, password);
          passwordRef = res.reference;
          if (!(await persist({ password_ref: passwordRef }))) return;
          persistedPasswordInputRef.current = { plain: password, ref: passwordRef, kind: passwordKind };
        }
      }
      // Step 2: create the reusable Proxy session (retry reuses the same one).
      const now = Math.floor(Date.now() / 1000);
      const kind = cfg.kind === "socks5" ? "socks5" : "http";
      const port = cfg.port || 3128;
      const host = cfg.host.trim();
      const username = cfg.username.trim();
      const signature = `${kind}|${host}|${port}|${username}|${passwordRef}`;
      let id = createdSessionRef.current?.signature === signature
        ? createdSessionRef.current.id
        : null;
      if (!id) {
        id = crypto.randomUUID();
        // Keep the intended id for retries so a failed/uncertain write cannot
        // create a second proxy session.
        createdSessionRef.current = { signature, id };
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
        } catch (e) {
          setMsg({ ok: false, text: String(e) });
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
          text: `Proxy session saved, but switching the application proxy did not complete${detail}. Retry to apply it.`,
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
      {!embedded && <div
        className={`flex items-center gap-3 rounded border p-3 cursor-pointer transition-colors ${
          cfg.enabled
            ? "border-[var(--taomni-accent)]/40 bg-[var(--taomni-accent)]/5"
            : "border-[var(--taomni-divider)] bg-[var(--taomni-bg)]"
        }`}
        onClick={() => persist({ enabled: !cfg.enabled })}
      >
        <div className="flex-1">
          <div className="text-ui-body font-semibold">{t("settings.appProxyEnable")}</div>
          <div className="text-ui-small text-[var(--taomni-text-muted)]">{t("settings.appProxyEnableDesc")}</div>
        </div>
        <div className={`w-9 h-5 rounded-full transition-colors relative ${cfg.enabled ? "bg-[var(--taomni-accent)]" : "bg-[var(--taomni-divider)]"}`}>
          <div className={`absolute top-0.5 w-4 h-4 rounded-full bg-white transition-transform ${cfg.enabled ? "translate-x-4" : "translate-x-0.5"}`} />
        </div>
      </div>}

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
            (proxySessions.length > 0 ? (
              <div>
                <div className="text-ui-small text-[var(--taomni-text-muted)] mb-1">{t("settings.appProxySessionSelect")}</div>
                <select
                  data-testid={testIdPrefix ? `${testIdPrefix}-session` : undefined}
                  className="taomni-input h-8 w-full text-ui-body"
                  value={cfg.session_id}
                  onChange={(e) => persist({ session_id: e.target.value })}
                >
                  <option value="">{t("settings.appProxySessionPlaceholder")}</option>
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
                <input
                  type="number"
                  data-testid={testIdPrefix ? `${testIdPrefix}-port` : undefined}
                  className="taomni-input h-7 w-24 text-ui-body"
                  aria-label={t("settings.appProxyPort")}
                  placeholder={t("settings.appProxyPort")}
                  value={cfg.port || ""}
                  onChange={(e) => persist({ port: parseInt(e.target.value, 10) || 0 })}
                />
              </div>
              <input
                type="text"
                data-testid={testIdPrefix ? `${testIdPrefix}-username` : undefined}
                className="taomni-input h-7 w-full text-ui-body"
                aria-label={t("settings.appProxyUsername")}
                  placeholder={t("settings.appProxyUsername")}
                value={cfg.username}
                onChange={(e) => persist({ username: e.target.value })}
              />
              {/* Password (vault-backed). Only a vault ref is persisted. */}
              <div className="flex gap-2">
                <input
                  type="password"
                  data-testid={testIdPrefix ? `${testIdPrefix}-password` : undefined}
                  className="taomni-input h-7 flex-1 text-ui-body"
                  placeholder={cfg.password_ref ? t("settings.appProxyPasswordStored") : t("settings.appProxyPassword")}
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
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
                {cfg.password_ref && (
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
              disabled={testing}
            >
              {testing ? <Loader2 className="w-3 h-3 animate-spin" /> : null}
              {testing ? t("sessionEditor2.proxyTestTesting") : testLabel ?? t("settings.appProxyTest")}
            </button>
            {msg && (
              <span className={`text-ui-small break-all max-w-full ${msg.ok ? "text-ui-success" : "text-ui-danger"}`}>{msg.text}</span>
            )}
          </div>
          {!embedded && <div className="text-ui-caption text-[var(--taomni-text-muted)]">{t("settings.appProxyUpdaterNote")}</div>}
        </>
      )}
    </div>
  );
}
