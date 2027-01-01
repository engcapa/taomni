import { invoke } from "@tauri-apps/api/core";
import type { AppProxyConfig } from "./proxy";

export type ProxyArea = "application" | "browser";
export interface SafeProxyFields {
  projectionVersion?: 1;
  area?: ProxyArea;
  editId?: string;
  hasUsername?: boolean;
  hasPassword?: boolean;
  hasSession?: boolean;
  activeEndpoint?: { host: string; port: number; kind: string; needsPassword: boolean };
  usernameChange?: string;
  passwordChange?: string;
  sessionChange?: string;
}

export interface ProxyChoice {
  id: string;
  name: string;
  host: string;
  port: number;
}

/** Storage keys stay in Core. Empty compatibility fields must never clear
 * an existing secret when the user changes an unrelated setting. */
export function decodeProxy(config: AppProxyConfig): AppProxyConfig {
  const fields = { username: "", password_ref: "", session_id: "" };
  const { enabled, mode, kind, port } = config;
  if (config.projectionVersion !== 1 || config.area !== "application") {
    // A legacy or foreign response supplies no endpoint or edit authority.
    return {
      projectionVersion: 1, enabled: Boolean(enabled), mode, kind, host: "", port,
      hasUsername: Boolean(config.username), hasPassword: Boolean(config.password_ref),
      hasSession: Boolean(config.session_id), ...fields,
    };
  }
  const { activeEndpoint, editId, hasUsername, hasPassword, hasSession } = config;
  return {
    projectionVersion: 1, area: config.area, editId, enabled, mode, kind, host: config.host,
    port, hasUsername, hasPassword, hasSession, ...fields,
    ...(activeEndpoint ? { activeEndpoint: {
      host: activeEndpoint.host, port: activeEndpoint.port, kind: activeEndpoint.kind,
      needsPassword: activeEndpoint.needsPassword,
    } } : {}),
  };
}

function editor(config: AppProxyConfig) {
  const { area, editId } = config;
  if (config.projectionVersion !== 1 || area !== "application" ||
      typeof editId !== "string" || !editId.trim()) {
    throw new Error("proxy-editor-stale");
  }
  return { area, editId };
}

export function proxyEdit(config: AppProxyConfig) {
  const { editId } = editor(config);
  const { enabled, mode, kind, host, port, usernameChange, passwordChange, sessionChange } = config;
  return {
    editId, enabled, mode, kind, host, port,
    ...(usernameChange === undefined ? {} : { usernameChange }),
    ...(passwordChange === undefined ? {} : { passwordChange }),
    ...(sessionChange === undefined ? {} : { sessionChange }),
  };
}

export async function proxyChoices(config: AppProxyConfig) {
  return invoke<ProxyChoice[]>("proxy_editor_options", editor(config));
}

export async function stageProxyPassword(config: AppProxyConfig, password: string) {
  return invoke<string>("proxy_editor_stage", { ...editor(config), password });
}

export async function discardProxyPassword(config: AppProxyConfig, change: string) {
  return invoke<void>("proxy_editor_discard", { ...editor(config), change });
}

export async function testOwnedProxy(config: AppProxyConfig) {
  return invoke<string>("proxy_editor_test", { area: config.area, edit: proxyEdit(config) });
}

export async function saveOwnedProxySession(config: AppProxyConfig) {
  return invoke<string>("proxy_editor_save_session", { area: config.area, edit: proxyEdit(config) });
}
