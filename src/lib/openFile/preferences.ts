import { DEFAULT_OFFICE_OPEN_MIB, validOfficeOpenMiB } from "../../../src-tauri/crates/taomni-plugin-api/frontend/taofficeLimits";
import { create } from "zustand";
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
  htmlNetwork: "block" | "ask";
  htmlScripts: boolean;
  htmlProxyMode: "app" | "custom" | "none";
  htmlCustomProxy: AppProxyConfig;
}
export const FILE_OPEN_PREFERENCES_KEY = "taomni.fileOpen.preferences.v1";
export const DEFAULT_FILE_OPEN_PREFERENCES: FileOpenPreferences = {
  officeOpenMiB: DEFAULT_OFFICE_OPEN_MIB,
  defaultHandler: "taomni", associations: {}, markdownImageDir: "assets",
  markdownImageTemplate: "image-{date}-{time}.png", convertTables: true,
  markdownRestrictRemoteImages: false, markdownProxyMode: "app",
  markdownCustomProxy: { enabled: true, mode: "manual", session_id: "", kind: "http", host: "", port: 3128, username: "", password_ref: "" },
  wrap: true, fontSize: 13, htmlNetwork: "block", htmlScripts: true,
  htmlProxyMode: "app", htmlCustomProxy: { enabled: true, mode: "manual", session_id: "", kind: "http", host: "", port: 3128, username: "", password_ref: "" },
};

const VALID_HANDLERS = new Set<string>(["taomni", "notepad", "workspace", "system", "taoffice"]);
// Legacy local-HTML policy fields. Kept readable for the one-time migration to
// the browser preference service and for version rollback; new UI writes only
// file associations and the remaining File Open settings.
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
    htmlNetwork: value.htmlNetwork === "ask" ? "ask" : "block",
    htmlScripts: value.htmlScripts !== false,
    htmlProxyMode: value.htmlProxyMode === "custom" || value.htmlProxyMode === "none" ? value.htmlProxyMode : "app",
    htmlCustomProxy: { ...defaults.htmlCustomProxy, ...(value.htmlCustomProxy && typeof value.htmlCustomProxy === "object" ? value.htmlCustomProxy : {}), enabled: true },
  };
}
function read(): FileOpenPreferences {
  try { return validated(JSON.parse(localStorage.getItem(FILE_OPEN_PREFERENCES_KEY) ?? "{}")); }
  catch { return { ...DEFAULT_FILE_OPEN_PREFERENCES, associations: {} }; }
}
export const useFileOpenPreferences = create<FileOpenPreferences>(() => read());
export function officeOpenBytes(): number {
  return useFileOpenPreferences.getState().officeOpenMiB * 1024 * 1024;
}
export function setFileOpenPreferences(patch: Partial<FileOpenPreferences>): void {
  const current = useFileOpenPreferences.getState();
  const existing = readStoredRaw();
  const touchesLegacy = LEGACY_HTML_KEYS.some((key) => key in patch);
  let next = validated({ ...current, ...patch });
  if (!touchesLegacy && existing && LEGACY_HTML_KEYS.some((key) => key in existing)) {
    // Unrelated File Open edits must not overwrite legacy HTML values that the
    // browser migration or a version rollback still needs to read.
    const legacy = validated(existing as Partial<FileOpenPreferences>);
    next = { ...next, htmlNetwork: legacy.htmlNetwork, htmlScripts: legacy.htmlScripts, htmlProxyMode: legacy.htmlProxyMode, htmlCustomProxy: legacy.htmlCustomProxy };
  }
  const stored: Record<string, unknown> = { ...next };
  const keepLegacy = touchesLegacy || Boolean(existing && LEGACY_HTML_KEYS.some((key) => key in existing));
  if (!keepLegacy) for (const key of LEGACY_HTML_KEYS) delete stored[key];
  localStorage.setItem(FILE_OPEN_PREFERENCES_KEY, JSON.stringify(stored));
  useFileOpenPreferences.setState(next, true);
}
export function resetFileOpenPreferences(): void {
  // Reset file associations and other File Open settings while keeping any
  // legacy HTML policy values in place for migration/rollback.
  const existing = readStoredRaw();
  const legacy = existing && LEGACY_HTML_KEYS.some((key) => key in existing)
    ? LEGACY_HTML_KEYS.reduce<Partial<FileOpenPreferences>>((fields, key) => {
        (fields as Record<string, unknown>)[key] = existing[key];
        return fields;
      }, {})
    : {};
  setFileOpenPreferences({ ...DEFAULT_FILE_OPEN_PREFERENCES, associations: {}, ...legacy });
}
function readStoredRaw(): Record<string, unknown> | null {
  try {
    const raw = localStorage.getItem(FILE_OPEN_PREFERENCES_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as unknown;
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed as Record<string, unknown> : null;
  } catch { return null; }
}
if (typeof window !== "undefined") window.addEventListener("storage", (event) => {
  if (event.key === FILE_OPEN_PREFERENCES_KEY || event.key === null) useFileOpenPreferences.setState(read(), true);
});
