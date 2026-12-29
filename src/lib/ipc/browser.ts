/**
 * IPC contract for the built-in desktop browser (design §5.1/§5.2).
 *
 * Browser commands are routed through Core's browser service, not the plugin
 * registry. All structures use camelCase except the reused `AppProxyConfig`
 * (snake_case) so the shared AppProxyPanel can edit browser routes directly.
 */
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import {decodeProxy,proxyEdit} from "./proxyEditor";
import type { AppProxyConfig } from "./proxy";
import type { BrowserBinding, CapabilityState } from "./browserIdentity";

export const BROWSER_PROTOCOL = 1;
export const BROWSER_CHANGE_EVENT = "browser://change";
export const BROWSER_OPEN_REQUEST_EVENT = "browser://open-request";
export const BROWSER_PREFERENCES_EVENT = "browser://preferences";
export const BROWSER_COMMAND_EVENT = "browser://command";
export const BROWSER_EXIT_REQUEST_EVENT = "browser://exit-request";
export const BROWSER_EXIT_STATUS_EVENT = "browser://exit-status";
export const DEFAULT_SEARCH_TEMPLATE = "https://www.bing.com/search?q={query}";
export const GOOGLE_SEARCH_TEMPLATE = "https://www.google.com/search?q={query}";
export const DUCKDUCKGO_SEARCH_TEMPLATE = "https://duckduckgo.com/?q={query}";
export const ZOOM_LEVELS = [0.5, 0.67, 0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0] as const;

export type BrowserErrorCode =
  | "UNAVAILABLE"
  | "STALE_OWNER"
  | "UNSUPPORTED"
  | "INVALID_URL"
  | "POLICY_DENIED"
  | "PROXY_FAILED"
  | "TLS_FAILED"
  | "TIMEOUT"
  | "CANCELLED"
  | "STORAGE_FAILED"
  | "SOURCE_CHANGED"
  | "INTEGRITY_FAILED"
  | "ENGINE_CRASHED"
  | "NOT_FOUND"
  | "TOO_LARGE"
  | "OVERWRITE_REQUIRED"
  | "EXISTS";

export interface BrowserError {
  code: BrowserErrorCode;
  retryable: boolean;
  detailId?: string;
  message?: string;
  certificate?: {subject?:string|null;issuer?:string|null};
  /** Original client request id for request-bearing identity/decision commands. */
  requestId?: string;
}

const ERROR_CODES = new Set<string>([
  "UNAVAILABLE", "STALE_OWNER", "UNSUPPORTED", "INVALID_URL", "POLICY_DENIED",
  "PROXY_FAILED", "TLS_FAILED", "TIMEOUT", "CANCELLED", "STORAGE_FAILED",
  "SOURCE_CHANGED", "INTEGRITY_FAILED", "ENGINE_CRASHED", "NOT_FOUND",
  "TOO_LARGE", "OVERWRITE_REQUIRED", "EXISTS",
]);

export function isBrowserError(value: unknown): value is BrowserError {
  if (!value || typeof value !== "object") return false;
  const candidate = value as Partial<BrowserError>;
  return typeof candidate.code === "string" && ERROR_CODES.has(candidate.code)
    && typeof candidate.retryable === "boolean";
}

/** Normalize any rejected invoke payload into the unified browser error shape. */
export function toBrowserError(error: unknown, fallback: BrowserErrorCode = "UNAVAILABLE"): BrowserError {
  if (isBrowserError(error)) return error;
  if (typeof error === "string") {
    try {
      const parsed = JSON.parse(error) as unknown;
      if (isBrowserError(parsed)) return parsed;
    } catch {
      /* plain string error */
    }
  }
  const message = error instanceof Error ? error.message : typeof error === "string" ? error : "";
  return { code: fallback, retryable: true, ...(message ? { message } : {}) };
}

export function browserErrorMessage(error: unknown): string {
  if (isBrowserError(error)) return error.message ?? error.detailId ?? error.code;
  if (error instanceof Error) return error.message;
  return String(error ?? "Browser operation failed");
}

export type BrowserLinkTarget = "internal" | "system";
export type BrowserNetworkMode = "app" | "custom" | "none";
export type BrowserTabKind = "web" | "local";
export type BrowserTabPhase = "blank" | "deferred" | "loading" | "ready" | "stopped" | "failed" | "crashed";
export type BrowserOpenDisposition = "opened" | "focused" | "queued";

export interface CapabilityLimitation {
  capability: string;
  code: string;
  detailId: string;
}

export interface BrowserCaps {
  isolated: boolean;
  routes: BrowserNetworkMode[];
  persistentSites: boolean;
  liveMove: boolean;
  find: boolean;
  downloadKinds: ("managed-get" | "native-response")[];
  engine: string;
  limitations: CapabilityLimitation[];
  /** Extended capability state (DEC-01); absent in older payloads. */
  capabilities?: CapabilityState[];
}

export interface BrowserLocalPreview {
  developmentOrigin?: string;
  project?: import("./browserProjects").ProjectRow;
  url: string;
  token: string;
  allowNetwork: boolean;
  proxyMode: BrowserNetworkMode;
}

export interface BrowserLocalTab {
  path: string;
  name: string;
  readOnlyReason?: string;
  allowScripts: boolean;
  allowNetwork: boolean;
  preview?: BrowserLocalPreview;
  needsOpen: boolean;
  documentGeneration: number;
  source: string;
  proxyMode?: BrowserNetworkMode;
}

export interface BrowserTab {
  id: string;
  kind: BrowserTabKind;
  order: number;
  pinned: boolean;
  title: string;
  committedUrl: string | null;
  pendingUrl: string | null;
  navId: number;
  phase: BrowserTabPhase;
  canGoBack: boolean;
  canGoForward: boolean;
  zoom: number;
  error?: BrowserError;
  /** Method-aware retry target for failed/crashed pages (S04). */
  retry?: BrowserRetryTarget;
  local?: BrowserLocalTab;
}

export interface BrowserRetryTarget {
  url: string;
  /** Normalized original method when known; absent means engine-unknown. */
  method?: string;
  /** True only when the original request was a known GET. */
  replayable: boolean;
}

/** Alias matching the Core wire name for a tab projection. */
export type BrowserTabSnapshot = BrowserTab;

export interface BrowserGroup {
  id: string;
  windowLabel: string;
  activeTabId: string | null;
  tabs: BrowserTab[];
}

export type RestoreEntryStatus = "restorable" | "unrestorable";

export interface BrowserRestoreEntry {
  id: string;
  kind: BrowserTabKind;
  title: string;
  url?: string;
  path?: string;
  pinned: boolean;
  zoom: number;
  status: RestoreEntryStatus;
  reason?: string;
  readOnlyReason?: string;
  source?: string;
}

export interface BrowserPendingRestore {
  generation: number;
  entries: BrowserRestoreEntry[];
  promptDismissed: boolean;
  totalRestorable: number;
}

export type BrowserDownloadState =
  | "choosing" | "connecting" | "downloading" | "verifying" | "completed"
  | "pausing" | "paused" | "cancelling" | "cancelled" | "failed"
  | "needsSource" | "restartRequired";

export interface BrowserDownloadVerifier {
  kind: "etag" | "lastModified" | "none" | string;
  value?: string;
}

export interface BrowserDownloadTask {
  id: string;
  fileName: string;
  targetPath?: string;
  tabId?: string;
  displayHost?: string;
  state: BrowserDownloadState;
  receivedBytes: number;
  totalBytes: number | null;
  percent: number | null;
  bytesPerSecond?: number;
  etaSeconds?: number;
  expectedSha256?: string;
  actualSha256?: string;
  checksumKind?: string;
  transport?: "managed-get" | "engine-managed";
  verifier: BrowserDownloadVerifier;
  canPause: boolean;
  canResume: boolean;
  canCancel: boolean;
  canRetry: boolean;
  canCleanup: boolean;
  route: string;
  routeChanged: boolean;
  restarted: boolean;
  error?: BrowserError;
  restartReason?: string;
  createdAt: number;
  updatedAt: number;
  completedAt?: number;
  version: number;
}

export interface BrowserDownloadOffer {
  offerId: string;
  tabId?: string;
  sourceOrigin?: string;
  suggestedName: string;
  size: number | null;
  mime?: string;
  kind: "managed-get" | "native-response" | string;
  createdAt: number;
  expiresAt: number;
}

export interface BrowserDownloadDecision {
  decisionId: string;
  routeLabel?: string;
  warningCode?: string;
  kind: "overwrite" | "risk" | "cleanup" | "restart" | string;
  offerId?: string;
  taskId?: string;
  fileName?: string;
  targetPath?: string;
  messageCode?: string;
}

export interface BrowserDownloadDelta {
  task?: BrowserDownloadTask;
  offer?: BrowserDownloadOffer;
  decision?: BrowserDownloadDecision;
  removedTaskId?: string;
  removedOfferId?: string;
  removedDecisionId?: string;
}

export interface BrowserSnapshot {
  revision: number;
  group: BrowserGroup;
  pendingRestore?: BrowserPendingRestore | null;
  downloads: BrowserDownloadTask[];
  offers: BrowserDownloadOffer[];
  decisions: BrowserDownloadDecision[];
}

export interface BrowserBookmark {
  id: string;
  title: string;
  url: string;
  createdAt: number;
  updatedAt?: number;
}

export interface BrowserHistoryEntry {
  id: string;
  url: string;
  title: string;
  visitedAt: number;
}

export interface BrowserHistoryPage {
  entries: BrowserHistoryEntry[];
  nextCursor?: string;
  total?: number;
}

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
  /** Present when a browser proxy switch needs explicit leave/rebuild confirmation. */
  leaveRequired?: BrowserLeaveRequirement;
}

export interface BrowserLeaveItem {
  tabId: string;
  /** Sanitized `scheme://host[:port]` origin only. */
  source: string;
}

export interface BrowserLeaveRequirement {
  token: string;
  state: "allowed" | "needs-confirm" | "unknown";
  items: BrowserLeaveItem[];
  platformLeaveSupported: boolean;
  rebuildViews: string[];
}

export interface BrowserDataClearOptions {
  clearHistory?: boolean;
  clearRestore?: boolean;
  clearSiteData?: boolean;
  clearDownloadRecords?: boolean;
}

export interface BrowserDataClearResult {
  cleared: string[];
  failed: { scope: string; error: BrowserError }[];
}

export interface BrowserLocalGrant {
  grantId: string;
  path: string;
  name: string;
  source: string;
  readOnlyReason?: string;
  expiresAt: number;
}

export interface BrowserRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export type BrowserOpenResource =
  | { kind: "home" }
  | { kind: "web"; url: string }
  | { kind: "local"; grantId: string };

export interface BrowserOpenRequest {
  requestId: string;
  source: string;
  resource: BrowserOpenResource;
}

export interface BrowserOpenResult {
  operationId: string;
  disposition: BrowserOpenDisposition;
  /** Stable browser tab reference for local-open callers (design §1 html migration). */
  tabId?: string;
}

export interface BrowserMount {
  pendingHandoffs?: string[];
  leaseId: string;
  epoch: number;
  groupId: string;
  caps: BrowserCaps;
  snapshot: BrowserSnapshot;
  /** Optional window/context/lease binding (DEC-01). */
  binding?: BrowserBinding;
}

export interface BrowserApplyResult {
  accepted: boolean;
  revision: number;
  operationId?: string;
  result?: unknown;
}

export interface BrowserChange {
  epoch: number;
  groupId: string;
  revision: number;
  tabId?: string;
  navId?: number;
  kind: "snapshot" | "tab" | "download" | "find" | "notice" | string;
  delta: unknown;
}

export interface BrowserFindDelta {
  tabId: string;
  navId: number;
  query: string;
  /** -1 means the engine confirmed a match but cannot report the total. */
  matches: number;
  current: number;
  failed: boolean;
}

export interface BrowserNoticeDelta {
  url?: string;
  tabId?: string;
  code: string;
  detailId?: string;
  action?: string;
}

export interface BrowserOpenRequestEvent {
  operationId: string;
  groupId: string;
  resource: BrowserOpenResource;
  mode: "open" | "focus";
}

export interface BrowserCommandEvent {
  command: string;
  tabId?: string;
}

export type BrowserLibraryOperation =
  | { kind: "add"; title: string; url: string }
  | { kind: "update"; id: string; title: string; url: string }
  | { kind: "remove"; id: string };

export type BrowserAction =
  | { type: "permission.answer"; tabId:string;request:string;choice:"allow-once"|"allow-session"|"always-allow"|"deny"|"always-deny" }
  | { type:"protocol.details";tabId:string;request:string;reveal:boolean }
  | { type: "popup.answer"; tabId: string; request: string; decision: "once" | "session" | "always" | "deny" | "always-deny" }
  | { type: "create"; url?: string; active?: boolean; pinned?: boolean; background?: boolean }
  | { type: "select"; tabId: string }
  | { type: "move"; tabId: string; toIndex: number }
  | { type: "pin"; tabId: string; pinned?: boolean }
  | { type: "tab.claim"; tabId: string }
  | { type: "navigate"; tabId: string; url: string }
  | { type: "back"; tabId: string }
  | { type: "forward"; tabId: string }
  | { type: "reload"; tabId: string }
  | { type: "stop"; tabId: string }
  | { type: "zoom"; tabId: string; delta?: number; reset?: boolean }
  | { type: "find"; tabId: string; text?: string; direction?: "next" | "previous"; clear?: boolean }
  | { type: "close"; tabId: string }
  | { type: "closeOthers"; tabId: string }
  | { type: "closeRight"; tabId: string }
  | { type: "closeAll" }
  | { type: "close.prepare"; kind: "tab" | "others" | "right" | "all" | "window"; tabId?: string; docs: LocalDocSnapshot[] }
  | { type: "close.commit"; operationId: string; decisions: LocalDocDecision[]; confirmedLeave?: string[] }
  | { type: "close.cancel"; operationId: string }
  | { type: "reopen" }
  | { type: "layout"; rect: BrowserRect; visible: boolean; layoutSeq: number }
  | { type: "focus"; target: "page" | "chrome"; tabId?: string }
  | { type: "local.open"; tabId?: string; grantId: string; requestId?: string }
  | { type: "local.reload"; tabId: string }
  | { type: "local.network"; tabId: string; allow: boolean }
  | { type: "session.restore"; generation?: number }
  | { type: "session.defer" }
  | { type: "session.discard" }
  | { type: "history.read"; cursor?: string; limit?: number; query?: string; site?: string }
  | { type: "history.remove"; id: string }
  | { type: "history.clear"; clearRestore?: boolean; clearSiteData?: boolean; clearDownloadRecords?: boolean }
  | { type: "library.read" }
  | { type: "library.apply"; operation: BrowserLibraryOperation }
  | { type: "siteData.clear" }
  | { type: "preferences.read" }
  | { type: "preferences.write"; expectedRevision: number; preferences: BrowserPreferences; confirmedLeave?: string[]; leaveToken?: string }
  | { type: "network.read" }
  | { type: "network.write"; network: BrowserNetworkPreferences; confirmedLeave?: string[]; leaveToken?: string }
  | { type: "transfer.prepare"; tabIds: string[]; target: "detached" | "main"; docs?: LocalDocSnapshot[] }
  | { type: "transfer.confirm"; transferId: string; confirmedLeave?: string[] }
  | { type: "transfer.ready"; transferId: string }
  | { type: "transfer.abort"; transferId: string }
  | { type: "download.choose"; offerId: string; path?: string | null; overwrite?: boolean }
  | { type: "download.pause"; taskId: string }
  | { type: "download.resume"; taskId: string }
  | { type: "download.cancel"; taskId: string }
  | { type: "download.retry"; taskId: string }
  | { type: "download.removeRecord"; taskId: string }
  | { type: "download.cleanup"; taskId: string }
  | { type: "download.reveal"; taskId: string }
  | { type: "download.answer"; decisionId: string; choice: "overwrite" | "cancel" | "restart" | "cleanup" | "keep" | "keep-both" | "allow-once" | "use-route" | "save-here" };

export interface LocalDocSnapshot {
  tabId: string;
  path: string;
  editVersion?: number;
  dirty?: boolean;
  readOnly?: boolean;
  decision?: "saved" | "discarded" | "none" | string;
}

export interface LocalDocDecision {
  tabId: string;
  editVersion?: number;
  decision: "saved" | "discarded" | "cancelled";
}

let requestCounter = 0;
export function nextBrowserRequestId(prefix = "req"): string {
  requestCounter += 1;
  const random = typeof crypto !== "undefined" && typeof crypto.randomUUID === "function"
    ? crypto.randomUUID()
    : `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;
  return `${prefix}-${random}-${requestCounter}`;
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

export async function browserRequestOpen(request: BrowserOpenRequest, options?:{explicitIdentityId?:string;moduleId?:string}): Promise<BrowserOpenResult> {
  return invoke<BrowserOpenResult>("browser_request_open", { request, ...options });
}

export async function browserOpen(args: {
  mountId: string;
  groupId?: string;
  transferId?: string;
  protocol?: number;
}): Promise<BrowserMount> {
  return invoke<BrowserMount>("browser_open", {
    mountId: args.mountId,
    ...(args.groupId ? { groupId: args.groupId } : {}),
    ...(args.transferId ? { transferId: args.transferId } : {}),
    protocol: args.protocol ?? BROWSER_PROTOCOL,
  });
}

export async function browserApply(args: {
  leaseId: string;
  epoch: number;
  requestId?: string;
  baseRevision: number;
  action: BrowserAction;
}): Promise<BrowserApplyResult> {
  return invoke<BrowserApplyResult>("browser_apply", {
    leaseId: args.leaseId,
    epoch: args.epoch,
    requestId: args.requestId ?? nextBrowserRequestId("apply"),
    baseRevision: args.baseRevision,
    action:args.action.type==="network.write"?{...args.action,network:{...args.action.network,custom:proxyEdit(args.action.network.custom)}}
     :args.action.type==="preferences.write"?{...args.action,preferences:toWire(args.action.preferences)}:args.action,
  });
}

export async function browserSnapshot(leaseId: string, epoch: number): Promise<BrowserSnapshot> {
  return invoke<BrowserSnapshot>("browser_snapshot", { leaseId, epoch });
}

export async function browserRelease(leaseId: string, epoch: number): Promise<void> {
  return invoke<void>("browser_release", { leaseId, epoch });
}

export async function browserLocalGrant(args: {
  path: string;
  source: string;
  readOnlyReason?: string;
  requestId?: string;
}): Promise<BrowserLocalGrant> {
  return invoke<BrowserLocalGrant>("browser_local_grant", {
    path: args.path,
    source: args.source,
    ...(args.source === "mail-attachment" ? {language:document.documentElement.lang.toLowerCase().startsWith("zh")?"zh":"en"} : {}),
    ...(args.readOnlyReason ? { readOnlyReason: args.readOnlyReason } : {}),
    ...(args.requestId ? { requestId: args.requestId } : {}),
  });
}

export async function browserPopupPermissions(revoke?: string): Promise<string[]> {
  return invoke<string[]>("browser_popup_permissions", { revoke });
}

function toWire(p:BrowserPreferences){return {...p,network:{...p.network,custom:proxyEdit(p.network.custom)},localHtml:{...p.localHtml,network:{...p.localHtml.network,custom:proxyEdit(p.localHtml.network.custom)}}};}
function fromWire(p:BrowserPreferences):BrowserPreferences{return {...p,network:{...p.network,custom:decodeProxy(p.network.custom)},localHtml:{...p.localHtml,network:{...p.localHtml.network,custom:decodeProxy(p.localHtml.network.custom)}}};}
export async function browserPreferencesRead(): Promise<BrowserPreferences> {
  return fromWire(await invoke<BrowserPreferences>("browser_preferences_read"));
}

export async function browserPreferencesWrite(
  expectedRevision: number,
  preferences: BrowserPreferences,
  confirmation?: { confirmedLeave?: string[]; leaveToken?: string },
): Promise<BrowserPreferencesWriteResult> {
  const result=await invoke<BrowserPreferencesWriteResult>("browser_preferences_write", {
    expectedRevision,
    preferences:toWire(preferences),
    ...(confirmation?.confirmedLeave ? { confirmedLeave: confirmation.confirmedLeave } : {}),
    ...(confirmation?.leaveToken ? { leaveToken: confirmation.leaveToken } : {}),
  });
  return result.preferences?{...result,preferences:fromWire(result.preferences)}:result;
}

/**
 * Narrow trusted-shell maintenance command used by Settings when no browser
 * mount/lease exists. It runs the same cleanup service as browser_apply's
 * history.clear/siteData.clear actions; the renderer owns confirmation.
 */
export async function browserDataClear(options: BrowserDataClearOptions): Promise<BrowserDataClearResult> {
  return invoke<BrowserDataClearResult>("browser_data_clear", {
    clearHistory: options.clearHistory ?? false,
    clearRestore: options.clearRestore ?? false,
    clearSiteData: options.clearSiteData ?? false,
    clearDownloadRecords: options.clearDownloadRecords ?? false,
  });
}

export async function browserLinkTargetRead(): Promise<{ linkTarget: BrowserLinkTarget; revision: number }> {
  return invoke<{ linkTarget: BrowserLinkTarget; revision: number }>("browser_link_target_read");
}

export function listenBrowserChanges(handler: (change: BrowserChange) => void): Promise<UnlistenFn> {
  return listen<BrowserChange>(BROWSER_CHANGE_EVENT, (event) => handler(event.payload));
}

/** Directed request for a detached window to run its app-exit preflight (S03). */
export interface BrowserExitRequestEvent {
  operationId: string;
  window: string;
  groupId: string;
  intent: "exit";
}

/** Directed app-exit batch status transition (S03). */
export interface BrowserExitStatusEvent {
  operationId: string;
  window: string;
  sourceWindow: string;
  receiptId?: string;
  status: "checking" | "approved" | "cancelled" | "failed" | "aborted" | "finalized";
  reason?: string;
  remaining: string[];
}

/**
 * App-exit preflight (review S03). These commands intentionally do not need a
 * browser lease: the main window may be on Explorer while hidden groups and
 * detached windows still hold edits.
 */
export async function browserExitPrepare(docs: LocalDocSnapshot[]): Promise<BrowserApplyResult> {
  return invoke<BrowserApplyResult>("browser_exit_prepare", { docs, language: document.documentElement.lang.toLowerCase().startsWith("zh") ? "zh" : "en" });
}

export async function browserExitCommit(
  operationId: string,
  decisions: LocalDocDecision[],
  confirmedLeave: string[],
): Promise<BrowserApplyResult> {
  return invoke<BrowserApplyResult>("browser_exit_commit", { operationId, decisions, confirmedLeave });
}

export async function browserExitCancel(operationId: string): Promise<BrowserApplyResult> {
  return invoke<BrowserApplyResult>("browser_exit_cancel", { operationId });
}

/** Confirm that this window applied its finalized exit discards. */
export async function browserExitFinalizeAck(operationId: string, receiptId?: string): Promise<{ accepted: boolean }> {
  return invoke<{ accepted: boolean }>("browser_exit_finalize_ack", { operationId, receiptId });
}

export interface BrowserAppProxyLeaveRequirement {
  token: string;
  state: string;
  items: { tabId: string; source: string }[];
  platformLeaveSupported: boolean;
  rebuildViews: string[];
}

export async function browserAppProxyPreflight(
  config?: import("./proxy").AppProxyConfig,
  expected?: import("./proxy").AppProxyConfig,
): Promise<BrowserAppProxyLeaveRequirement | null> {
  return invoke<BrowserAppProxyLeaveRequirement | null>(
    "browser_app_proxy_preflight",
    config ? { config:proxyEdit(config), expected:expected?proxyEdit(expected):undefined } : undefined,
  );
}

export function listenBrowserOpenRequests(handler: (request: BrowserOpenRequestEvent) => void): Promise<UnlistenFn> {
  return listen<BrowserOpenRequestEvent>(BROWSER_OPEN_REQUEST_EVENT, (event) => handler(event.payload));
}

export function listenBrowserExitRequests(handler: (event: BrowserExitRequestEvent) => void): Promise<UnlistenFn> {
  return listen<BrowserExitRequestEvent>(BROWSER_EXIT_REQUEST_EVENT, (event) => handler(event.payload));
}

export function listenBrowserExitStatus(handler: (event: BrowserExitStatusEvent) => void): Promise<UnlistenFn> {
  return listen<BrowserExitStatusEvent>(BROWSER_EXIT_STATUS_EVENT, (event) => handler(event.payload));
}

export function listenBrowserPreferences(handler: (event: { revision: number }) => void): Promise<UnlistenFn> {
  return listen<{ revision: number }>(BROWSER_PREFERENCES_EVENT, (event) => handler(event.payload));
}

export function listenBrowserCommands(handler: (event: BrowserCommandEvent) => void): Promise<UnlistenFn> {
  return listen<BrowserCommandEvent>(BROWSER_COMMAND_EVENT, (event) => handler(event.payload));
}

export interface BrowserTransferOwner {
  transferId: string;
  leaseId: string;
  epoch: number;
}

export function browserTransferAck(owner: BrowserTransferOwner, drafts: Record<string, string>): Promise<boolean> {
  return invoke<boolean>("browser_transfer_ack", { ...owner, drafts });
}

export function browserRetireEmptyMain({ leaseId, epoch, groupId }: Omit<BrowserTransferTarget, "tabId">): Promise<boolean> {
  return invoke("browser_retire_empty_main", { leaseId, epoch, groupId });
}

export type BrowserTransferTarget = Pick<BrowserTransferOwner, "leaseId" | "epoch"> & { groupId: string; tabId: string };

/** Recover only the notification ID. The normal one-shot take still checks the destination. */
export function browserTransferPending({ leaseId, epoch, groupId, tabId }: BrowserTransferTarget): Promise<string | null> {
  return invoke<string | null>("browser_transfer_pending", { leaseId, epoch, groupId, tabId });
}

export function browserTransferTake(owner: BrowserTransferOwner): Promise<Record<string, string> | null> {
  return invoke<Record<string, string> | null>("browser_transfer_take", { ...owner });
}

/** Read-only: Core may return the original commit of an empty source that
 * still owes its own acknowledgment. A reply is untrusted until revalidated. */
export function browserTransferCloseReceipt(owner: BrowserTransferOwner, sourceGroupId: string): Promise<unknown> {
  return invoke<unknown>("browser_transfer_close_receipt", { ...owner, sourceGroupId });
}
