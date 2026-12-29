/** A failed live change must never disclose a raw native exception, endpoint,
 * credential or user-entered text. Only known contract values select UI copy. */
export type SaveReason = "cancelled" | "changed" | "unavailable" | "offline" | "invalid" | "busy" | "not-saved";
export type ProxyFeedback = { ok: boolean; text: string; reason?: SaveReason; purpose?: "test" };

export function reasonFor(error: unknown): Exclude<SaveReason, "cancelled"> {
  const detail = typeof error === "string" ? error
    : error instanceof Error ? error.message
    : error && typeof error === "object" && "detailId" in error ? error.detailId : null;
  if (typeof detail !== "string") return "not-saved";
  if (["proxy-editor-stale", "proxy-preflight-stale"].includes(detail)) return "changed";
  if (detail === "proxy-session-busy" || detail === "database busy") return "busy";
  if (detail === "preflight offline") return "offline";
  if (["proxy-editor-owner", "proxy-settings-owner", "proxy-editor-identity", "proxy-editor-window",
    "vault-locked", "proxy-vault-write"].includes(detail)) return "unavailable";
  if (["invalid-proxy-host", "invalid-proxy-mode", "invalid-proxy-password",
    "invalid-proxy-username", "proxy-editor-input"].includes(detail)) return "invalid";
  return "not-saved";
}

export const messageKeys: Record<SaveReason, string> = {
  busy: "proxySessionBusy",
  cancelled: "proxySaveCancelled", changed: "proxySaveChanged", unavailable: "proxySaveUnavailable",
  offline: "proxyPreflightOffline", invalid: "proxySaveInvalid", "not-saved": "proxySaveFailed",
};
