/** Frozen shape of the old writer for migration fixtures only. No IPC. */
import type { AppProxyConfig } from "../lib/ipc/proxy";

export const DEFAULT_SEARCH_TEMPLATE = "https://www.bing.com/search?q={query}";
export type BrowserLinkTarget = "internal" | "system";
export type BrowserNetworkMode = "app" | "custom" | "none";
export interface BrowserNetworkPreferences {
  mode: BrowserNetworkMode;
  custom: AppProxyConfig;
}

export interface BrowserLocalHtmlPreferences {
  scripts: boolean;
  networkPolicy: "block" | "ask";
  network: BrowserNetworkPreferences;
}

export interface BrowserPreferences {
  /** Compare-only public regular identity. Null for non-regular, absent on older hosts. Never selects a store. */
  regularOwner?: string | null;
  schemaVersion: number;
  revision: number;
  linkTarget: BrowserLinkTarget;
  searchTemplate: string;
  network: BrowserNetworkPreferences;
  localHtml: BrowserLocalHtmlPreferences;
}

export interface BrowserPreferencesWriteResult {
  accepted: boolean;
  conflict: boolean;
  revision: number;
  preferences?: BrowserPreferences;
}

export function defaultBrowserPreferences(): BrowserPreferences {
  return {
    schemaVersion: 1,
    revision: 0,
    linkTarget: "internal",
    searchTemplate: DEFAULT_SEARCH_TEMPLATE,
    network: {
      mode: "none",
      custom: { enabled: true, mode: "manual", session_id: "", kind: "http", host: "", port: 3128, username: "", password_ref: "" },
    },
    localHtml: {
      scripts: true,
      networkPolicy: "block",
      network: {
        mode: "app",
        custom: { enabled: true, mode: "manual", session_id: "", kind: "http", host: "", port: 3128, username: "", password_ref: "" },
      },
    },
  };
}

export async function browserPreferencesRead(): Promise<BrowserPreferences> {
  throw new Error("Only fixture readers are available");
}

export async function browserPreferencesWrite(
  _expected: number, _preferences: BrowserPreferences,
): Promise<BrowserPreferencesWriteResult> {
  throw new Error("Only fixture writers are available");
}
