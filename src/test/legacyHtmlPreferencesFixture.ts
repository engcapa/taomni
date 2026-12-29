/**
 * Historical V1 writer retained exclusively as regression input for the
 * old migration tests. No application or renderer startup may invoke it.
 * The previous release migrated local-HTML preferences stored in
 * `taomni.fileOpen.preferences.v1` into the browser preference service
 * (`browser_preferences.local_html`).
 *
 * Rules (html-migration.md §5, contract §1):
 * - Only Vault references (`vault:<id>`) or empty password references migrate;
 *   plaintext or unknown references are dropped and the user must reconfigure.
 * - Corrupt fields fall back to safe defaults and reasons are reported.
 * - A custom proxy with missing fields is saved as-is (so the editor can finish
 *   it) but never permits networking; Core fails closed with PROXY_FAILED.
 * - The migration marker is written only after the browser preference write
 *   succeeds. The legacy key is retained for version rollback.
 * - Concurrent callers share one transaction; conflicts re-read the latest
 *   revision and re-apply only `localHtml`.
 */
import {
  browserPreferencesRead,
  browserPreferencesWrite,
  defaultBrowserPreferences,
  type BrowserLocalHtmlPreferences,
  type BrowserNetworkPreferences,
  type BrowserPreferences,
} from "./legacyHtmlPreferenceStore";
import type { AppProxyConfig } from "../lib/ipc/proxy";
import { FILE_OPEN_PREFERENCES_KEY } from "../lib/openFile/preferences";

export const LOCAL_HTML_MIGRATION_KEY = "taomni.browser.localHtmlMigrated.v1";
export const LOCAL_HTML_MIGRATION_EVENT = "taomni:browser-local-html-migrated";

export type LegacyHtmlMigrationReason =
  | "legacy-corrupt"
  | "scripts-invalid"
  | "network-invalid"
  | "proxy-mode-invalid"
  | "proxy-invalid"
  | "proxy-incomplete"
  | "proxy-password-ref-dropped"
  | "proxy-password-ref-missing"
  | "conflict"
  | "read-failed"
  | "write-failed"
  | "permission-denied";

export interface LegacyHtmlMigrationNotice {
  /** `none`: nothing to migrate; `migrated`: committed; `partial`: committed with fallbacks; `failed`: not committed, legacy data retained. */
  status: "none" | "migrated" | "partial" | "failed";
  reasons: LegacyHtmlMigrationReason[];
  migratedAt?: number;
  revision?: number;
  /** Public ordinary identity at commit; never a routing input or a private-context identifier. */
  owner?: string;
  /** True when a custom proxy is selected but incomplete or its credentials are unavailable. */
  networkBlocked?: boolean;
  detail?: string;
}

export interface LegacyHtmlMigrationResult {
  /** `already` means a committed migration marker already exists. */
  status: "migrated" | "already" | "none" | "failed";
  notice: LegacyHtmlMigrationNotice;
}

interface StoredMarker extends LegacyHtmlMigrationNotice {
  version: 1;
}

interface LegacyHtmlFields {
  scripts: boolean;
  networkPolicy: "block" | "ask";
  proxyMode: "app" | "custom" | "none";
  customProxy: AppProxyConfig;
}

const VALID_PROXY_MODES = new Set(["app", "custom", "none"]);
const DEFAULT_CUSTOM_PROXY: AppProxyConfig = defaultBrowserPreferences().localHtml.network.custom;

function reasonsUnique(reasons: LegacyHtmlMigrationReason[]): LegacyHtmlMigrationReason[] {
  return Array.from(new Set(reasons));
}

function isVaultReference(value: unknown): value is string {
  return typeof value === "string" && (value === "" || value.startsWith("vault:"));
}

function readRawLegacy(): { present: boolean; value: Record<string, unknown> | null; corrupt: boolean } {
  let raw: string | null;
  try { raw = localStorage.getItem(FILE_OPEN_PREFERENCES_KEY); } catch { return { present: false, value: null, corrupt: false }; }
  if (raw === null) return { present: false, value: null, corrupt: false };
  try {
    const parsed = JSON.parse(raw) as unknown;
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return { present: true, value: null, corrupt: true };
    return { present: true, value: parsed as Record<string, unknown>, corrupt: false };
  } catch {
    return { present: true, value: null, corrupt: true };
  }
}

/** Validate the custom proxy payload; never let plaintext credentials migrate. */
export function sanitizeLegacyCustomProxy(raw: unknown, mode: "app" | "custom" | "none", reasons: LegacyHtmlMigrationReason[]): AppProxyConfig {
  const source = raw && typeof raw === "object" && !Array.isArray(raw) ? raw as Record<string, unknown> : null;
  const base: AppProxyConfig = { ...DEFAULT_CUSTOM_PROXY, enabled: true };
  if (!source) {
    if (mode === "custom") {
      reasons.push("proxy-invalid");
      reasons.push("proxy-incomplete");
    }
    return base;
  }
  const proxyMode = source.mode === "session" ? "session" : "manual";
  const kind = source.kind === "socks5" ? "socks5" : "http";
  const host = typeof source.host === "string" ? source.host.trim() : "";
  const port = typeof source.port === "number" && Number.isInteger(source.port) ? source.port : Number(source.port);
  const sessionId = typeof source.session_id === "string" ? source.session_id.trim() : "";
  const username = typeof source.username === "string" ? source.username : "";
  let passwordRef = typeof source.password_ref === "string" ? source.password_ref : "";
  if (!isVaultReference(passwordRef)) {
    reasons.push("proxy-password-ref-dropped");
    passwordRef = "";
  }
  if (source.enabled === false && mode === "custom") reasons.push("proxy-invalid");
  const proxy: AppProxyConfig = {
    enabled: true,
    mode: proxyMode,
    session_id: sessionId,
    kind,
    host,
    port: Number.isFinite(port) ? Math.trunc(port) : base.port,
    username,
    password_ref: passwordRef,
  };
  if (mode === "custom") {
    const incomplete = proxyMode === "session"
      ? !sessionId || !Number.isFinite(port) || proxy.port <= 0 || proxy.port > 65535
      : !host || !Number.isFinite(port) || proxy.port <= 0 || proxy.port > 65535 || (source.kind !== undefined && source.kind !== "http" && source.kind !== "socks5");
    if (incomplete) reasons.push("proxy-incomplete");
    if (proxy.password_ref === "" && typeof source.password_ref === "string" && source.password_ref.trim() !== "") {
      reasons.push("proxy-password-ref-dropped");
    } else if (source.password_ref === undefined || source.password_ref === "") {
      // Empty is valid for proxies that need no authentication.
    }
  }
  return proxy;
}

/** Read and validate legacy HTML preferences without touching browser storage. */
export function readLegacyHtmlPreferences(): { present: boolean; fields: LegacyHtmlFields; reasons: LegacyHtmlMigrationReason[]; corrupt: boolean } {
  const raw = readRawLegacy();
  const reasons: LegacyHtmlMigrationReason[] = [];
  const fields: LegacyHtmlFields = {
    scripts: true,
    networkPolicy: "block",
    proxyMode: "app",
    customProxy: { ...DEFAULT_CUSTOM_PROXY, enabled: true },
  };
  if (!raw.present) return { present: false, fields, reasons, corrupt: false };
  if (raw.corrupt || !raw.value) {
    reasons.push("legacy-corrupt");
    return { present: true, fields, reasons, corrupt: true };
  }
  const value = raw.value;
  if (value.htmlScripts !== undefined) {
    if (typeof value.htmlScripts === "boolean") fields.scripts = value.htmlScripts;
    else reasons.push("scripts-invalid");
  }
  if (value.htmlNetwork !== undefined) {
    if (value.htmlNetwork === "block" || value.htmlNetwork === "ask") fields.networkPolicy = value.htmlNetwork;
    else reasons.push("network-invalid");
  }
  if (value.htmlProxyMode !== undefined) {
    if (typeof value.htmlProxyMode === "string" && VALID_PROXY_MODES.has(value.htmlProxyMode)) {
      fields.proxyMode = value.htmlProxyMode as LegacyHtmlFields["proxyMode"];
    } else {
      reasons.push("proxy-mode-invalid");
    }
  }
  fields.customProxy = sanitizeLegacyCustomProxy(value.htmlCustomProxy, fields.proxyMode, reasons);
  return { present: true, fields, reasons: reasonsUnique(reasons), corrupt: false };
}

function readMarker(): StoredMarker | null {
  try {
    const raw = localStorage.getItem(LOCAL_HTML_MIGRATION_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Partial<StoredMarker>;
    if (!parsed || parsed.version !== 1 || !["none", "migrated", "partial", "failed"].includes(String(parsed.status))) return null;
    return {
      version: 1,
      status: parsed.status as StoredMarker["status"],
      reasons: Array.isArray(parsed.reasons) ? parsed.reasons.filter((item): item is LegacyHtmlMigrationReason => typeof item === "string") : [],
      ...(typeof parsed.migratedAt === "number" ? { migratedAt: parsed.migratedAt } : {}),
      ...(Number.isSafeInteger(parsed.revision) && Number(parsed.revision) >= 0 ? { revision: parsed.revision } : {}),
      ...(typeof parsed.owner === "string" && parsed.owner.length > 0 && parsed.owner.length <= 128 ? { owner: parsed.owner } : {}),
      ...(typeof parsed.networkBlocked === "boolean" ? { networkBlocked: parsed.networkBlocked } : {}),
      ...(typeof parsed.detail === "string" ? { detail: parsed.detail } : {}),
    };
  } catch { return null; }
}

function writeMarker(notice: LegacyHtmlMigrationNotice): void {
  try {
    const marker: StoredMarker = { version: 1, ...notice };
    localStorage.setItem(LOCAL_HTML_MIGRATION_KEY, JSON.stringify(marker));
  } catch { /* A restricted WebView keeps the migration retryable on the next launch. */ }
}

function noticeFromMarker(marker: StoredMarker): LegacyHtmlMigrationNotice {
  const { version: _version, ...notice } = marker;
  return notice;
}

let lastNotice: LegacyHtmlMigrationNotice | null = null;
let inflight: Promise<LegacyHtmlMigrationResult> | null = null;

/** Synchronous view for the settings panel: committed marker or last in-memory result. */
export function readLegacyHtmlMigrationNotice(): LegacyHtmlMigrationNotice {
  if (lastNotice) return lastNotice;
  const marker = readMarker();
  if (marker) return noticeFromMarker(marker);
  return { status: "none", reasons: [] };
}

function buildLocalHtml(fields: LegacyHtmlFields): BrowserLocalHtmlPreferences {
  const network: BrowserNetworkPreferences = fields.proxyMode === "custom"
    ? { mode: "custom", custom: { ...fields.customProxy, enabled: true } }
    : { mode: fields.proxyMode, custom: { ...DEFAULT_CUSTOM_PROXY, enabled: true } };
  return { scripts: fields.scripts, networkPolicy: fields.networkPolicy, network };
}

function proxyMissing(fields: LegacyHtmlFields, reasons: LegacyHtmlMigrationReason[]): boolean {
  if (fields.proxyMode !== "custom") return false;
  const proxy = fields.customProxy;
  const incomplete = reasons.includes("proxy-incomplete") || reasons.includes("proxy-invalid");
  const credentialsDropped = reasons.includes("proxy-password-ref-dropped");
  const needsSession = proxy.mode === "session" && !proxy.session_id;
  const needsHost = proxy.mode !== "session" && !proxy.host;
  return incomplete || credentialsDropped || needsSession || needsHost;
}

function applyLocalHtml(preferences: BrowserPreferences, localHtml: BrowserLocalHtmlPreferences): BrowserPreferences {
  return {
    ...preferences,
    schemaVersion: preferences.schemaVersion ?? 1,
    localHtml: {
      scripts: localHtml.scripts,
      networkPolicy: localHtml.networkPolicy,
      network: {
        mode: localHtml.network.mode,
        custom: { ...preferences.localHtml?.network?.custom, ...localHtml.network.custom, enabled: true },
      },
    },
  };
}

function emitNotice(notice: LegacyHtmlMigrationNotice): void {
  lastNotice = notice;
  if (typeof window !== "undefined" && typeof window.dispatchEvent === "function") {
    window.dispatchEvent(new CustomEvent(LOCAL_HTML_MIGRATION_EVENT, { detail: notice }));
  }
}

function nonRegularResult(): LegacyHtmlMigrationResult {
  // Do not write a shared marker, issue another command, or surface another profile's notice.
  return { status: "none", notice: { status: "none", reasons: [] } };
}

async function runMigration(initial?: BrowserPreferences): Promise<LegacyHtmlMigrationResult> {
  const existingMarker = readMarker();
  if (existingMarker) {
    const notice = noticeFromMarker(existingMarker);
    lastNotice = notice;
    return { status: "already", notice };
  }
  // Local HTML can also open before Settings mounts. Resolve the current
  // Core owner before even reading the shared rollback input in that path.
  if (!initial) {
    try { initial = await browserPreferencesRead(); }
    catch {
      const notice: LegacyHtmlMigrationNotice = { status: "failed", reasons: ["read-failed"] };
      emitNotice(notice);
      return { status: "failed", notice };
    }
  }
  if (initial.regularOwner === null) return nonRegularResult();
  const legacy = readLegacyHtmlPreferences();
  if (!legacy.present) {
    const notice: LegacyHtmlMigrationNotice = { status: "none", reasons: [] };
    writeMarker(notice);
    emitNotice(notice);
    return { status: "none", notice };
  }
  const localHtml = buildLocalHtml(legacy.fields);
  const baseReasons = legacy.reasons;
  const missing = proxyMissing(legacy.fields, baseReasons);
  let attemptReasons = [...baseReasons];
  let detail: string | undefined;
  let originalOwner = initial?.regularOwner;
  for (let attempt = 0; attempt < 3; attempt++) {
    let current: BrowserPreferences;
    try {
      current = attempt === 0 && initial ? initial : await browserPreferencesRead();
    } catch (error) {
      const notice: LegacyHtmlMigrationNotice = {
        status: "failed",
        reasons: reasonsUnique([...baseReasons, "read-failed"]),
        detail: error instanceof Error ? error.message : String(error),
      };
      emitNotice(notice);
      return { status: "failed", notice };
    }
    if (attempt > 0 && current.regularOwner !== originalOwner) {
      return { status: "failed", notice: { status: "failed", reasons: ["permission-denied"],
        ...(typeof originalOwner === "string" ? { owner: originalOwner } : {}) } };
    }
    if (current.regularOwner === null) return nonRegularResult();
    originalOwner = current.regularOwner;
    const next = applyLocalHtml(current, localHtml);
    try {
      const result = await browserPreferencesWrite(current.revision, next);
      if (result.accepted) {
        if (result.preferences && result.preferences.regularOwner !== originalOwner) {
          return { status: "failed", notice: { status: "failed", reasons: ["permission-denied"],
            ...(typeof originalOwner === "string" ? { owner: originalOwner } : {}) } };
        }
        const reasons = reasonsUnique(attemptReasons);
        const notice: LegacyHtmlMigrationNotice = {
          status: reasons.length ? "partial" : "migrated",
          reasons,
          migratedAt: Date.now(),
          revision: result.revision,
          ...(typeof originalOwner === "string" ? { owner: originalOwner } : {}),
          networkBlocked: missing,
        };
        writeMarker(notice);
        emitNotice(notice);
        return { status: "migrated", notice };
      }
      if (!result.conflict) {
        const notice: LegacyHtmlMigrationNotice = {
          status: "failed",
          reasons: reasonsUnique([...baseReasons, "write-failed"]),
          detail: "Browser preferences write was rejected",
        };
        emitNotice(notice);
        return { status: "failed", notice };
      }
      // Conflict: read the latest revision on the next loop iteration and
      // re-apply only `localHtml`, preserving concurrent edits elsewhere.
      if (!attemptReasons.includes("conflict")) attemptReasons.push("conflict");
      detail = `revision ${current.revision} -> ${result.revision}`;
      continue;
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      const permission = /POLICY_DENIED|permission/i.test(message);
      const notice: LegacyHtmlMigrationNotice = {
        status: "failed",
        reasons: reasonsUnique([...baseReasons, permission ? "permission-denied" : "write-failed"]),
        detail: message,
      };
      emitNotice(notice);
      return { status: "failed", notice };
    }
  }
  const notice: LegacyHtmlMigrationNotice = {
    status: "failed",
    reasons: reasonsUnique([...baseReasons, "conflict"]),
    detail: detail ?? "Preference write conflicted repeatedly",
  };
  emitNotice(notice);
  return { status: "failed", notice };
}

/**
 * Idempotent, concurrency-safe migration entry. Called on first local HTML open,
 * browser initialisation and from the browser settings panel.
 */
export function ensureLegacyHtmlPreferencesMigrated(initial?: BrowserPreferences): Promise<LegacyHtmlMigrationResult> {
  if (initial?.regularOwner === null) return Promise.resolve(nonRegularResult());
  if (inflight) return inflight;
  const committed = readMarker();
  if (committed) {
    const notice = noticeFromMarker(committed);
    lastNotice = notice;
    return Promise.resolve({ status: "already", notice });
  }
  inflight = runMigration(initial).finally(() => { inflight = null; });
  return inflight;
}

/** Test-only: reset module memory so each test starts from a clean transaction. */
export function resetLegacyHtmlMigrationForTests(): void {
  lastNotice = null;
  inflight = null;
}
