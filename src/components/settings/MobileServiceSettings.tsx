import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useLocale, useT } from "../../lib/i18n";
import { qrSvgModel, type QrSvgModel } from "../../lib/mfa/qrSvg";
import { FeishuAdapterSettings } from "./FeishuAdapterSettings";
import { mobileSettingsError } from "./mobileSettingsError";
import { MobileHostSettings } from "./MobileHostSettings";

interface Device { device_id: string; label: string; origin: string | null; last_used_at: number }
interface Status { enabled: boolean; address: string | null; failed_attempts: number; devices: Device[]; allow_open_sessions?: boolean; allow_screen_capture?: boolean }

export function MobileServiceSettings() {
  const t = useT();
  const { locale } = useLocale();
  const [status, setStatus] = useState<Status>({ enabled: false, address: null, failed_attempts: 0, devices: [] });
  const [lan, setLan] = useState(false);
  const [portDraft, setPortDraft] = useState("8787");
  const portNumber = /^[0-9]{1,5}$/.test(portDraft) ? Number(portDraft) : null;
  const validPort = portNumber !== null && portNumber <= 65535;
  const [statusRead, setStatusRead] = useState<"checking" | "confirmed" | "unconfirmed">("checking");
  const sequence = useRef(0);
  const changing = useRef(false);
  const confirmedAddress = useRef<string | null>(null);
  const [listenerChange, setListenerChange] = useState<"none" | "starting" | "stopping" | "start-confirmed" | "stop-confirmed" | "start-not-confirmed" | "stop-not-confirmed">("none");
  const [endpoint, setEndpoint] = useState("");
  const [code, setCode] = useState("");
  const [expires, setExpires] = useState(0);
  const [qr, setQr] = useState<QrSvgModel | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [readError, setReadError] = useState("");

  const clearPresentation = useCallback(() => {
    setCode(""); setQr(null); setExpires(0);
  }, []);
  const invalidate = useCallback(() => {
    confirmedAddress.current = null;
    clearPresentation(); setEndpoint(""); setStatusRead("unconfirmed");
  }, [clearPresentation]);
  const confirmStatus = useCallback((value: Status) => {
    if (!value || typeof value.enabled !== "boolean" || !Array.isArray(value.devices)
        || !Number.isInteger(value.failed_attempts) || value.failed_attempts < 0
        || (value.enabled ? (typeof value.address !== "string" || !value.address.trim()) : value.address !== null)) {
      invalidate();
      throw new Error("listener_status_unconfirmed");
    }
    if (confirmedAddress.current !== value.address || !value.enabled) {
      clearPresentation();
      setEndpoint(value.address || "");
    }
    confirmedAddress.current = value.address;
    setStatus(value);
    setStatusRead("confirmed");
    setReadError("");
  }, [clearPresentation, invalidate]);
  useEffect(() => {
    let disposed = false;
    const refresh = () => {
      if (changing.current) return;
      const issued = ++sequence.current;
      const current = () => !disposed && !changing.current && issued === sequence.current;
      void invoke<Status>("mobile_status").then(value => {
        if (current()) confirmStatus(value);
      }).catch(e => {
        if (current()) { invalidate(); setReadError(String(e)); }
      });
    };
    refresh();
    const timer = setInterval(refresh, 3000);
    return () => { disposed = true; ++sequence.current; clearInterval(timer); };
  }, [confirmStatus, invalidate]);
  useEffect(() => {
    let disposed = false;
    if (!code || !endpoint) { setQr(null); return; }
    void qrSvgModel(JSON.stringify({ endpoint, pairing_code: code })).then(value => {
      if (!disposed) setQr(value);
    }).catch(() => { if (!disposed) setQr(null); });
    return () => { disposed = true; };
  }, [endpoint, code]);
  useEffect(() => {
    if (!expires) return;
    const timer = setTimeout(() => { setCode(""); setQr(null); }, Math.max(0, expires - Date.now()));
    return () => clearTimeout(timer);
  }, [expires]);

  async function act(fn: () => Promise<void>, readsServiceState = false) {
    if (changing.current) return;
    changing.current = true;
    // Older passive reads must never hide a running listener, claim it stayed
    // running after Stop, or overwrite a newer user-confirmed permission state.
    ++sequence.current;
    setBusy(true);
    setError("");
    try { await fn(); } catch (error) {
      if (readsServiceState) invalidate();
      setError(String(error));
    } finally { changing.current = false; setBusy(false); }
  }

  return <section data-testid="mobile-settings" className="mb-5 rounded-md border border-[var(--taomni-divider)] bg-[var(--taomni-panel-bg)] p-3 text-ui-body">
    <h3 className="font-semibold text-ui-title">{t("mobileSettings.title")}</h3>
    <p className="mt-1 mb-3 text-[var(--taomni-text-muted)]">{t("mobileSettings.description")}</p>
    <div className="flex flex-wrap items-center gap-3">
      <label>
        <input data-testid="mobile-settings-lan" type="checkbox" checked={lan} disabled={busy || status.enabled} onChange={e => setLan(e.target.checked)} />
        {" "}{t("mobileSettings.allowLan")}
      </label>
      <label>
        {t("mobileSettings.port")}{" "}
        <input data-testid="mobile-settings-port" className="w-20 border rounded px-2 py-1" type="number" value={portDraft} min={0} max={65535} required aria-invalid={!validPort} disabled={busy || status.enabled} onChange={e => setPortDraft(e.target.value)} />
      </label>
      <button type="button" data-testid="mobile-settings-toggle" className="border rounded px-3 py-1.5" disabled={busy || (!status.enabled && (statusRead !== "confirmed" || !validPort))} onClick={() => void act(async () => {
        if (!status.enabled && (statusRead !== "confirmed" || !validPort)) return;
        const stopping = status.enabled;
        clearPresentation();
        setListenerChange(stopping ? "stopping" : "starting");
        try {
          const next = await invoke<Status>(stopping ? "mobile_stop" : "mobile_start", stopping ? {} : { lan, port: portNumber });
          confirmStatus(next);
          if (next.enabled === !stopping) {
            setListenerChange(stopping ? "stop-confirmed" : "start-confirmed");
          } else {
            setListenerChange(stopping ? "stop-not-confirmed" : "start-not-confirmed");
            setError(stopping ? "listener_stop_not_confirmed" : "listener_start_not_confirmed");
          }
        } catch (e) {
          setListenerChange(stopping ? "stop-not-confirmed" : "start-not-confirmed");
          throw e;
        }
      }, true)}>{t(status.enabled ? "mobileSettings.disable" : "mobileSettings.enable")}</button>
    </div>
    <MobileHostSettings />
    <label className="mt-3 block">
      <input data-testid="mobile-settings-open-sessions" type="checkbox" checked={!!status.allow_open_sessions} disabled={busy || statusRead !== "confirmed"} onChange={e => {
        const enabled = e.target.checked;
        void act(async () => {
          await invoke("mobile_set_open_sessions", { enabled });
          confirmStatus(await invoke<Status>("mobile_status"));
        }, true);
      }} />
      {" "}{t("mobileSettings.allowOpenSessions")}
    </label>
    <p className="mt-1 text-[var(--taomni-text-muted)]">{t("mobileSettings.openSessionsHint")}</p>
    <label className="mt-3 block">
      <input data-testid="mobile-settings-screen-capture" type="checkbox" checked={!!status.allow_screen_capture} disabled={busy || statusRead !== "confirmed"} onChange={e => {
        const enabled = e.target.checked;
        void act(async () => {
          await invoke("mobile_set_screen_capture", { enabled });
          confirmStatus(await invoke<Status>("mobile_status"));
        }, true);
      }} />
      {" "}{t("mobileSettings.allowScreenCapture")}
    </label>
    <p className="mt-1 text-[var(--taomni-text-muted)]">{t("mobileSettings.screenCaptureHint")}</p>
    <p className="mt-3" data-testid="mobile-settings-status" role="status" data-listener-change={listenerChange}
      data-state={statusRead === "confirmed" ? (status.enabled ? "running" : "disabled") : statusRead}
      aria-busy={statusRead === "checking" || busy}>{statusRead !== "confirmed"
        ? t(statusRead === "checking" ? "mobileSettings.checkingStatus" : "mobileSettings.unconfirmedStatus")
        : status.enabled ? t("mobileSettings.running", { address: status.address ?? "" }) : t("mobileSettings.stopped")}</p>
    {status.enabled && statusRead === "confirmed" && <div className="mt-3 space-y-3">
      <p className="text-[var(--taomni-text-muted)]">{t("mobileSettings.networkWarning")}</p>
      <label className="block">
        {t("mobileSettings.endpoint")}
        <input data-testid="mobile-settings-endpoint" className="mt-1 block w-full border rounded px-2 py-1" value={endpoint} onChange={e => { clearPresentation(); setEndpoint(e.target.value); }} placeholder="https://pc.example.com" />
      </label>
      <button type="button" data-testid="mobile-settings-pair" className="border rounded px-3 py-1.5" disabled={busy} onClick={() => void act(async () => {
        const expected = confirmedAddress.current;
        if (expected === null) return;
        clearPresentation();
        const issued = await invoke<string>("mobile_pairing_code");
        const next = await invoke<Status>("mobile_status");
        confirmStatus(next);
        if (!next.enabled || next.address !== expected) {
          setError("listener_binding_changed");
          return;
        }
        setCode(issued); setExpires(Date.now() + 300000);
      }, true)}>{t("mobileSettings.generateCode")}</button>
      {code && <div>
        <p>{t("mobileSettings.codeExpiry")}</p>
        <code data-testid="mobile-settings-code" className="select-all break-all">{code}</code>
        {qr && <svg data-testid="mobile-settings-qr" role="img" aria-label={t("mobileSettings.qrLabel")} viewBox={`0 0 ${qr.size} ${qr.size}`} width="200" height="200" className="mt-3">
          <path fill="white" d={`M0 0h${qr.size}v${qr.size}H0z`} />
          <path fill="black" d={qr.path} />
        </svg>}
      </div>}
      <p data-testid="mobile-settings-failures">{t("mobileSettings.failedAttempts", { count: status.failed_attempts })}</p>
    </div>}
    <div className="mt-4">
      <h4 className="font-medium">{t("mobileSettings.devices")}</h4>
      <button type="button" data-testid="mobile-settings-refresh" className="border rounded px-2 py-1 mt-2" disabled={busy} onClick={() => void act(async () => {
        confirmStatus(await invoke<Status>("mobile_status"));
      }, true)}>{t("mobileSettings.refreshDevices")}</button>
      {status.devices.map(device => <div key={device.device_id} data-testid="mobile-settings-device" className="flex flex-wrap items-center justify-between gap-2 border-t mt-2 pt-2">
        <span>{device.label} · {device.origin || t("mobileSettings.nonBrowser")} · {new Date(device.last_used_at * 1000).toLocaleString(locale)}</span>
        <button type="button" data-testid="mobile-settings-revoke" className="border rounded px-2 py-1" disabled={busy} onClick={() => void act(async () => {
          await invoke("mobile_revoke", { deviceId: device.device_id });
          confirmStatus(await invoke<Status>("mobile_status"));
        })}>{t("mobileSettings.revokeDevice")}</button>
      </div>)}
      {!status.devices.length && <p className="text-[var(--taomni-text-muted)] mt-2">{t("mobileSettings.noDevices")}</p>}
    </div>
    <FeishuAdapterSettings mobileEnabled={status.enabled} />
    {(error || readError) && <p role="alert" data-testid="mobile-settings-error" className="mt-2 text-ui-danger">{mobileSettingsError(error || readError, t)}</p>}
  </section>;
}
