/** Browser preview only: keep global proxy projection independent from the
 * in-memory browser actor and from per-identity preferences. No native secret,
 * staged edit ID, review token or arbitrary credential is ever persisted.
 */
import type { AppProxyConfig } from "../../lib/ipc/proxy";

export const PREVIEW_APP_PROXY_KEY = "taomni.preview.application-proxy.v1";
export const initialPreviewAppProxy = (): AppProxyConfig => ({
  enabled: false, mode: "manual", session_id: "", kind: "http", host: "",
  port: 8080, username: "", password_ref: "",
});

function safeConfig(input: unknown): AppProxyConfig | undefined {
  if (!input || typeof input !== "object") return;
  const c = input as Partial<AppProxyConfig>;
  if (typeof c.enabled !== "boolean" || !["manual", "session"].includes(c.mode ?? "")
      || !["http", "socks5"].includes(c.kind ?? "") || typeof c.host !== "string"
      || c.host.length > 253 || !/^[a-zA-Z0-9.:\u005b\u005d-]*$/.test(c.host)
      || !Number.isInteger(c.port) || c.port! < 1 || c.port! > 65535
      || !["", "preview-configured-user"].includes(c.username ?? "")
      || c.password_ref !== "" || typeof c.session_id !== "string" || c.session_id.length > 256) return;
  return {
    enabled: c.enabled, mode: c.mode!, kind: c.kind!, host: c.host,
    port: c.port!, username: c.username ?? "", password_ref: "", session_id: c.session_id,
  };
}
export function readPreviewAppProxyStrict(storage: Pick<Storage, "getItem"> = localStorage): AppProxyConfig {
  const raw = storage.getItem(PREVIEW_APP_PROXY_KEY);
  if (raw === null) return initialPreviewAppProxy();
  const safe = safeConfig(JSON.parse(raw));
  if (!safe) throw new Error("proxy-preview-storage");
  return safe;
}
export function readPreviewAppProxy(storage: Pick<Storage, "getItem"> = localStorage): AppProxyConfig {
  try {
    return readPreviewAppProxyStrict(storage);
  } catch {
    return initialPreviewAppProxy();
  }
}
export function writePreviewAppProxy(config: AppProxyConfig, storage: Pick<Storage, "setItem"> = localStorage): void {
  const safe = safeConfig(config);
  if (!safe) throw new Error("proxy-preview-storage");
  storage.setItem(PREVIEW_APP_PROXY_KEY, JSON.stringify(safe));
}
