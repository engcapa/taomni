/** Isolated renderer preview of the Core application editor. The actual Vault,
 * connection test and session creation are only available through native IPC.
 */
import type { AppProxyConfig } from "../../lib/ipc/proxy";
import type { ProxyChoice } from "../../lib/ipc/proxyEditor";
import { loadSessions } from "./session";

interface Editor {
  id: string;
  base: string;
  expires: number;
  choices: Map<string, string>;
}
let editor: Editor | undefined;

export function resetProxyEditors(): void {
  editor = undefined;
}

export function denyProxyEdit(detailId: string, retryable = false): never {
  throw { code: retryable ? "UNAVAILABLE" : "POLICY_DENIED", retryable, detailId };
}

function safeHost(value: string): string {
  if (!value || value.length > 253 || !/^[a-zA-Z0-9.:\u005b\u005d-]+$/.test(value)) return "";
  try { return new URL("http://" + value).hostname ? value : ""; }
  catch { return ""; }
}

function endpoint(config: AppProxyConfig) {
  if (!config.enabled) return;
  let { host, port, kind } = config;
  let needsPassword = Boolean(config.password_ref);
  if (config.mode === "session") {
    const row = loadSessions().find(r => r.session_type === "Proxy" && r.id === config.session_id);
    if (!row) return;
    try {
      const options = JSON.parse(row.options_json);
      host = row.host;
      port = row.port;
      kind = options.proxyKind ?? "http";
      needsPassword = Boolean(options.passwordRef);
    } catch { return; }
  }
  if (safeHost(host) && Number.isInteger(port) && port > 0 && port <= 65535 && ["http", "socks5"].includes(kind)) {
    return { host, port, kind, needsPassword };
  }
}

function baseline(config: AppProxyConfig): string {
  const { enabled, mode, kind, host, port, username, password_ref, session_id } = config;
  return JSON.stringify([enabled, mode, kind, host, port, username, password_ref, session_id]);
}

function current(config: AppProxyConfig): Editor | undefined {
  if (editor && (editor.expires <= Date.now() || editor.base !== baseline(config))) {
    resetProxyEditors();
  }
  return editor;
}

export function applicationProxyView(config: AppProxyConfig, writable: boolean) {
  if (!writable) resetProxyEditors();
  else if (!current(config)) {
    editor = {
      id: crypto.randomUUID(),
      base: baseline(config),
      expires: Date.now() + 900_000,
      choices: new Map(),
    };
  }
  const activeEndpoint = endpoint(config);
  return {
    projectionVersion: 1, area: "application",
    enabled: config.enabled, mode: config.mode, kind: config.kind,
    host: safeHost(config.host), port: config.port,
    hasUsername: Boolean(config.username), hasPassword: Boolean(config.password_ref),
    hasSession: Boolean(config.session_id),
    ...(editor ? { editId: editor.id } : {}),
    ...(activeEndpoint ? { activeEndpoint } : {}),
  };
}

function lookup(config: AppProxyConfig, editId: unknown): Editor {
  const slot = current(config);
  if (!slot || slot.id !== editId) return denyProxyEdit("proxy-editor-stale");
  return slot;
}

function sessionOptions(slot: Editor): ProxyChoice[] {
  const rows = loadSessions().filter(r => r.session_type === "Proxy");
  if (rows.length > 512) return denyProxyEdit("proxy-session-limit");
  const previous = new Map([...slot.choices].map(([key, value]) => [value, key]));
  slot.choices.clear();
  return rows.map(row => {
    const id = previous.get(row.id) ?? crypto.randomUUID();
    slot.choices.set(id, row.id);
    return {
      id, name: row.name.replace(/[\x00-\x1f]/g, "").slice(0, 160),
      host: safeHost(row.host), port: row.port,
    };
  });
}

const editFields = new Set([
  "editId", "enabled", "mode", "kind", "host", "port", "usernameChange", "passwordChange", "sessionChange",
]);

export function planApplicationProxy(config: AppProxyConfig, input: unknown): AppProxyConfig {
  if (!input || typeof input !== "object") return denyProxyEdit("proxy-editor-input");
  const edit = input as Record<string, unknown>;
  if (Object.keys(edit).some(key => !editFields.has(key))) return denyProxyEdit("proxy-editor-input");
  const slot = lookup(config, edit.editId);
  const { enabled, mode, kind, host, port, usernameChange, passwordChange, sessionChange } = edit;
  if (typeof enabled !== "boolean" || typeof host !== "string" || (host !== "" && !safeHost(host)) ||
      (mode !== "manual" && mode !== "session") || (kind !== "http" && kind !== "socks5") ||
      typeof port !== "number" || !Number.isInteger(port) || port <= 0 || port > 65535) {
    return denyProxyEdit("proxy-editor-input");
  }
  const next = { ...config, enabled, mode, kind, host, port };
  if (host !== config.host || kind !== config.kind || port !== config.port) {
    next.username = "";
    next.password_ref = "";
  }
  if (usernameChange !== undefined) {
    if (typeof usernameChange !== "string" || usernameChange.length > 256 || /[\x00-\x1f]/.test(usernameChange)) {
      return denyProxyEdit("proxy-editor-input");
    }
    if (next.username !== usernameChange) next.password_ref = "";
    next.username = usernameChange ? "preview-configured-user" : "";
  }
  if (passwordChange !== undefined) {
    if (passwordChange !== "") return denyProxyEdit("native-vault-required");
    next.password_ref = "";
  }
  if (sessionChange !== undefined) {
    if (typeof sessionChange !== "string") return denyProxyEdit("proxy-editor-input");
    const selected = sessionChange === "" ? "" : slot.choices.get(sessionChange);
    if (selected === undefined || (selected && !loadSessions().some(row =>
      row.session_type === "Proxy" && row.id === selected))) {
      return denyProxyEdit("proxy-editor-stale");
    }
    next.session_id = selected;
  }
  return next;
}

export function applicationEditorCommand(
  cmd: string, config: AppProxyConfig, args: Record<string, unknown>,
) {
  if (args.area !== "application") return denyProxyEdit("proxy-editor-input");
  const slot = lookup(config, args.editId ?? (args.edit as { editId?: unknown } | undefined)?.editId);
  if (cmd === "proxy_editor_options") return sessionOptions(slot);
  if (cmd === "proxy_editor_discard") return;
  return denyProxyEdit("native-proxy-required");
}
