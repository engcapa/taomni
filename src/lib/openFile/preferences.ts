import { DEFAULT_OFFICE_OPEN_MIB, validOfficeOpenMiB } from "../../../src-tauri/crates/taomni-plugin-api/frontend/taofficeLimits";
import { create } from "zustand";
import { readLegacyFileOpenObject } from "./legacyDocumentEvidence";
import type { AppProxyConfig } from "../ipc/proxy";

export type FileHandler = "taomni" | "notepad" | "workspace" | "system" | "taoffice";
export interface FileOpenPreferences {
  officeOpenMiB: number;
  defaultHandler: "taomni" | "system";
  associations: Record<string, FileHandler>;
  markdownImageDir: string;
  markdownImageTemplate: string;
  markdownRestrictRemoteImages: boolean;
  markdownProxyMode: "app" | "custom" | "none";
  markdownCustomProxy: AppProxyConfig;
  convertTables: boolean;
  wrap: boolean;
  fontSize: number;
}
export const FILE_OPEN_PREFERENCES_KEY = "taomni.fileOpen.preferences.v1";
export const DEFAULT_FILE_OPEN_PREFERENCES: FileOpenPreferences = {
  officeOpenMiB: DEFAULT_OFFICE_OPEN_MIB,
  defaultHandler: "taomni", associations: {}, markdownImageDir: "assets",
  markdownImageTemplate: "image-{date}-{time}.png", convertTables: true,
  markdownRestrictRemoteImages: false, markdownProxyMode: "app",
  markdownCustomProxy: { enabled: true, mode: "manual", session_id: "", kind: "http", host: "", port: 3128, username: "", password_ref: "" },
  wrap: true, fontSize: 13,
};

const VALID_HANDLERS = new Set<string>(["taomni", "notepad", "workspace", "system", "taoffice"]);
// Retain exactly the old raw values for migration and rollback. Never
// manufacture a script opt-in or a network credential during another edit.
const RECOVERY_KEY = "taomni.fileOpen.recovered.v1";
const LEGACY_HTML_KEYS = ["htmlNetwork", "htmlScripts", "htmlProxyMode", "htmlCustomProxy"] as const;

function validated(value: Partial<FileOpenPreferences>): FileOpenPreferences {
  const defaults = DEFAULT_FILE_OPEN_PREFERENCES;
  return {
    officeOpenMiB: validOfficeOpenMiB(value.officeOpenMiB) ? value.officeOpenMiB : defaults.officeOpenMiB,
    defaultHandler: value.defaultHandler === "system" ? "system" : "taomni",
    associations: Object.fromEntries(
      Object.entries(value.associations ?? {}).filter(([key, handler]) => /^[a-z0-9_-]+$/i.test(key) && VALID_HANDLERS.has(handler)),
    ) as Record<string, FileHandler>,
    markdownImageDir: typeof value.markdownImageDir === "string" && value.markdownImageDir.trim() ? value.markdownImageDir : defaults.markdownImageDir,
    markdownImageTemplate: typeof value.markdownImageTemplate === "string" && value.markdownImageTemplate.trim() ? value.markdownImageTemplate : defaults.markdownImageTemplate,
    markdownRestrictRemoteImages: value.markdownRestrictRemoteImages === true,
    markdownProxyMode: value.markdownProxyMode === "custom" || value.markdownProxyMode === "none" ? value.markdownProxyMode : "app",
    markdownCustomProxy: { ...defaults.markdownCustomProxy, ...(value.markdownCustomProxy && typeof value.markdownCustomProxy === "object" ? value.markdownCustomProxy : {}), enabled: true },
    convertTables: value.convertTables !== false,
    wrap: value.wrap !== false,
    fontSize: typeof value.fontSize === "number" && Number.isFinite(value.fontSize) ? Math.max(10, Math.min(32, value.fontSize)) : defaults.fontSize,
  };
}
function read(): FileOpenPreferences {
  try {
    const raw = localStorage.getItem(RECOVERY_KEY) ?? localStorage.getItem(FILE_OPEN_PREFERENCES_KEY);
    return validated(JSON.parse(raw ?? "{}"));
  }
  catch { return { ...DEFAULT_FILE_OPEN_PREFERENCES, associations: {} }; }
}
export const useFileOpenPreferences = create<FileOpenPreferences>(() => read());
export function officeOpenBytes(): number {
  return useFileOpenPreferences.getState().officeOpenMiB * 1024 * 1024;
}
export function setFileOpenPreferences(patch: Partial<FileOpenPreferences>): void {
  const next = validated({ ...useFileOpenPreferences.getState(), ...patch });
  const existing = readLegacyFileOpenObject(key => localStorage.getItem(key));
  const stored: Record<string, unknown> = { ...next };
  if (existing.kind === "invalid" || existing.kind === "unreadable" || localStorage.getItem(RECOVERY_KEY) !== null) {
    // A malformed or duplicate-key legacy record must remain observable as
    // such. Store only unrelated edits separately until the owner migrates.
    localStorage.setItem(RECOVERY_KEY, JSON.stringify(stored));
  } else {
    if (existing.kind === "value") {
      for (const key of LEGACY_HTML_KEYS) {
        if (Object.hasOwn(existing.value, key)) stored[key] = existing.value[key];
      }
    }
    localStorage.setItem(FILE_OPEN_PREFERENCES_KEY, JSON.stringify(stored));
  }
  useFileOpenPreferences.setState(next, true);
}
export function resetFileOpenPreferences(): void {
  setFileOpenPreferences({ ...DEFAULT_FILE_OPEN_PREFERENCES, associations: {} });
}
if (typeof window !== "undefined") window.addEventListener("storage", (event) => {
  if (event.key === FILE_OPEN_PREFERENCES_KEY || event.key === RECOVERY_KEY || event.key === null) {
    useFileOpenPreferences.setState(read(), true);
  }
});
