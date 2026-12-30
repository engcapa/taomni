/**
 * Legacy HTML recovery conversion (html-migration.md §5, contract §5).
 *
 * Old viewer tabs, Explorer viewer tabs, workspace viewer tabs and mixed
 * workspace layout entries that pointed at the retired HTML preview are turned
 * into *pending local references* (`needsOpen`) instead of being restored
 * automatically. A pending reference carries only the path/identity needed for
 * an explicit re-grant; tokens, grants and network permissions are never
 * carried over. Source drafts (`mode: "source" | "notepad"`) stay on the
 * original Notepad recovery chain, and temporary copies are skipped.
 *
 * The pending list is committed before the cleaning snapshot is written back;
 * a failed write leaves the old record intact so the conversion can be retried.
 */
import { documentPathKey } from "./pathIdentity";
import { supportsFileViewer } from "./classifyFile";
import type { FileViewerTabInfo, Tab } from "../../types";

export const PENDING_LOCAL_HTML_KEY = "taomni.browser.localHtmlPending.v1";
export const PENDING_LOCAL_HTML_EVENT = "taomni:browser-local-html-pending";
const MAX_PENDING = 100;

export type PendingLocalHtmlOrigin = "viewer-tabs" | "explorer-tabs" | "workspace-tabs" | "workspace-layout";

export interface PendingLocalHtmlRef {
  docKey: string;
  path: string;
  name: string;
  source: "local" | "remote-temp" | "mail-attachment";
  readOnlyReason?: string;
  origin: PendingLocalHtmlOrigin;
  addedAt: number;
  /** Best-effort view state carried from legacy records. */
  view?: { device?: "desktop" | "tablet" | "mobile"; zoom?: number };
}

export interface LocalHtmlLikeViewer {
  path?: unknown;
  kind?: unknown;
  mode?: unknown;
  source?: unknown;
  readOnlyReason?: unknown;
  title?: unknown;
}

/** True for records that the retired preview rendered as a live HTML page. */
export function isRetiredPreviewViewer(viewer: LocalHtmlLikeViewer | undefined | null): boolean {
  if (!viewer || typeof viewer !== "object") return false;
  if (viewer.kind !== "html") return false;
  return viewer.mode !== "notepad" && viewer.mode !== "source";
}

function basename(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? path;
}

function makePendingRef(viewer: LocalHtmlLikeViewer, origin: PendingLocalHtmlOrigin): PendingLocalHtmlRef | null {
  if (typeof viewer.path !== "string" || !viewer.path.trim()) return null;
  const source = viewer.source ?? "local";
  // Temporary copies and old read-only attachments never become durable
  // recovery references. They are simply dropped from the restored set.
  if (source !== "local") return null;
  const path = viewer.path;
  const docKey = documentPathKey(path);
  return {
    docKey,
    path,
    name: basename(path),
    source,
    ...(typeof viewer.readOnlyReason === "string" && viewer.readOnlyReason ? { readOnlyReason: viewer.readOnlyReason } : {}),
    origin,
    addedAt: Date.now(),
  };
}

/** Parse the shared legacy key without granting authority to persisted fields.
 * Do not spread the stored object: subsequent writes must never copy old
 * permissions, request tokens or arbitrary display metadata back to disk.
 */
function durableReference(value: unknown): PendingLocalHtmlRef | null {
  if (!value || typeof value !== "object") return null;
  const ref = value as Partial<PendingLocalHtmlRef>;
  if (ref.source !== "local" || typeof ref.path !== "string" || !ref.path.trim()
    || typeof ref.docKey !== "string" || !ref.docKey
    || (ref.origin !== "viewer-tabs" && ref.origin !== "explorer-tabs"
      && ref.origin !== "workspace-tabs" && ref.origin !== "workspace-layout")) return null;
  if (ref.readOnlyReason !== undefined && typeof ref.readOnlyReason !== "string") return null;
  const view: PendingLocalHtmlRef["view"] = {};
  const device = ref.view?.device;
  if (device === "desktop" || device === "tablet" || device === "mobile") view.device = device;
  if (typeof ref.view?.zoom === "number" && Number.isFinite(ref.view.zoom)) view.zoom = ref.view.zoom;
  return {
    docKey: documentPathKey(ref.path),
    path: ref.path,
    name: basename(ref.path),
    source: "local",
    origin: ref.origin,
    addedAt: typeof ref.addedAt === "number" && Number.isFinite(ref.addedAt) ? ref.addedAt : 0,
    ...(ref.readOnlyReason ? { readOnlyReason: ref.readOnlyReason } : {}),
    ...(Object.keys(view).length ? { view } : {}),
  };
}

function loadPendingLocalHtml(): PendingLocalHtmlRef[] | null {
  try {
    const raw = localStorage.getItem(PENDING_LOCAL_HTML_KEY);
    if (raw === null) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return null;
    const seen = new Set<string>();
    return parsed.map(durableReference).filter((ref): ref is PendingLocalHtmlRef => {
      if (!ref || seen.has(ref.docKey)) return false;
      seen.add(ref.docKey);
      return true;
    });
  } catch { return null; }
}

export function readPendingLocalHtml(): PendingLocalHtmlRef[] {
  return loadPendingLocalHtml() ?? [];
}

/**
 * Append pending references, deduplicating by document identity (`docKey`).
 * Returns false when the storage write fails, leaving the caller free to keep
 * the legacy record for a later retry.
 */
export function enqueuePendingLocalHtml(refs: readonly PendingLocalHtmlRef[]): boolean {
  if (!refs.length) return true;
  // An unreadable list is not an empty list. Keep both sources for retry.
  const existing = loadPendingLocalHtml();
  if (existing === null) return false;
  const seen = new Set(existing.map((ref) => ref.docKey));
  const merged = [...existing];
  for (const candidate of refs) {
    const ref = durableReference(candidate);
    if (!ref || seen.has(ref.docKey)) continue;
    seen.add(ref.docKey);
    merged.push(ref);
  }
  const bounded = merged.slice(-MAX_PENDING);
  try {
    localStorage.setItem(PENDING_LOCAL_HTML_KEY, JSON.stringify(bounded));
  } catch { return false; }
  notifyPendingChanged();
  return true;
}

export function removePendingLocalHtml(docKey: string): void {
  const existing = loadPendingLocalHtml();
  if (existing === null) return;
  const next = existing.filter((ref) => ref.docKey !== docKey);
  try {
    if (next.length) localStorage.setItem(PENDING_LOCAL_HTML_KEY, JSON.stringify(next));
    else localStorage.removeItem(PENDING_LOCAL_HTML_KEY);
  } catch { /* Removal is best-effort; the card stays visible next launch. */ }
  notifyPendingChanged();
}

export function clearPendingLocalHtml(): void {
  try { localStorage.removeItem(PENDING_LOCAL_HTML_KEY); } catch { /* ignore */ }
  notifyPendingChanged();
}

function notifyPendingChanged(): void {
  if (typeof window !== "undefined" && typeof window.dispatchEvent === "function") {
    window.dispatchEvent(new Event(PENDING_LOCAL_HTML_EVENT));
  }
}

// ---------------------------------------------------------------------------
// Legacy `taomni.viewer.tabs.v1` snapshot
// ---------------------------------------------------------------------------

export interface LegacyViewerTabsSnapshot {
  tabs: Tab[];
  activeTabId: string | null;
}

export interface ConvertedViewerTabs {
  snapshot: LegacyViewerTabsSnapshot;
  pending: PendingLocalHtmlRef[];
  changed: boolean;
}

function validLegacyTab(tab: unknown, ids: Set<string>): tab is Tab {
  if (!tab || typeof tab !== "object") return false;
  const value = tab as Partial<Tab>;
  if (value.type !== "file-viewer" || typeof value.id !== "string" || ids.has(value.id)) return false;
  if (typeof value.title !== "string" || !value.fileViewer || typeof value.fileViewer.path !== "string") return false;
  if (!supportsFileViewer(value.fileViewer.kind)) return false;
  if (value.fileViewer.source && value.fileViewer.source !== "local") return false;
  return true;
}

/** Convert the raw `taomni.viewer.tabs.v1` value without touching browser storage. */
export function convertLegacyViewerTabs(raw: unknown): ConvertedViewerTabs {
  const value = raw && typeof raw === "object" ? raw as { tabs?: unknown; activeTabId?: unknown } : {};
  const ids = new Set<string>();
  const tabs: Tab[] = [];
  const pending: PendingLocalHtmlRef[] = [];
  let dropped = false;
  for (const candidate of Array.isArray(value.tabs) ? value.tabs : []) {
    if (!validLegacyTab(candidate, ids)) { dropped = true; continue; }
    ids.add(candidate.id);
    if (isRetiredPreviewViewer(candidate.fileViewer)) {
      const ref = makePendingRef(candidate.fileViewer as LocalHtmlLikeViewer, "viewer-tabs");
      if (ref) pending.push(ref);
      dropped = true;
      continue;
    }
    tabs.push(candidate);
  }
  const requestedActive = typeof value.activeTabId === "string" ? value.activeTabId : null;
  const activeTabId = requestedActive && tabs.some((tab) => tab.id === requestedActive)
    ? requestedActive
    : tabs[0]?.id ?? null;
  return {
    snapshot: { tabs, activeTabId },
    pending,
    changed: dropped || activeTabId !== requestedActive,
  };
}

// ---------------------------------------------------------------------------
// Legacy Explorer tab snapshot
// ---------------------------------------------------------------------------

export interface ConvertedExplorerTabs<T extends { tabs: Tab[]; activeTabId: string | null }> {
  snapshot: T;
  pending: PendingLocalHtmlRef[];
  changed: boolean;
}

/**
 * Strip legacy HTML preview tabs from a validated Explorer snapshot. Explorer
 * selection/directory records (`file-browser`) and source/Notepad HTML tabs are
 * preserved; the active/foreground references fall back to a kept tab.
 */
export function convertLegacyExplorerTabs<T extends {
  tabs: Tab[];
  activeTabId: string | null;
  foreground?: { kind: "main"; tabId: string } | { kind: "workspace"; workspaceId: string; tabId: string } | null;
  activeDocumentTabs?: Partial<Record<string, string>>;
}>(snapshot: T): ConvertedExplorerTabs<T> {
  const pending: PendingLocalHtmlRef[] = [];
  const kept: Tab[] = [];
  let changed = false;
  for (const tab of snapshot.tabs) {
    if (tab.type === "file-viewer" && isRetiredPreviewViewer(tab.fileViewer)) {
      const ref = makePendingRef(tab.fileViewer as LocalHtmlLikeViewer, "explorer-tabs");
      if (ref) pending.push(ref);
      changed = true;
      continue;
    }
    kept.push(tab);
  }
  if (!changed) return { snapshot, pending, changed: false };
  const keptIds = new Set(kept.map((tab) => tab.id));
  const activeTabId = snapshot.activeTabId && keptIds.has(snapshot.activeTabId)
    ? snapshot.activeTabId
    : kept.find((tab) => !tab.fileWorkspace)?.id ?? kept[0]?.id ?? null;
  const foreground = snapshot.foreground
    ? snapshot.foreground.tabId && keptIds.has(snapshot.foreground.tabId) ? snapshot.foreground : null
    : snapshot.foreground;
  let activeDocumentTabs = snapshot.activeDocumentTabs;
  if (activeDocumentTabs) {
    const filtered: Partial<Record<string, string>> = {};
    for (const [workspace, id] of Object.entries(activeDocumentTabs)) {
      if (typeof id === "string" && keptIds.has(id)) filtered[workspace as keyof typeof filtered] = id;
    }
    activeDocumentTabs = filtered;
  }
  return {
    snapshot: { ...snapshot, tabs: kept, activeTabId, ...(foreground === undefined ? {} : { foreground }), ...(activeDocumentTabs === undefined ? {} : { activeDocumentTabs }) },
    pending,
    changed: true,
  };
}

// ---------------------------------------------------------------------------
// Workspace collector (used by legacyWorkspaceViewers and mixedLayout)
// ---------------------------------------------------------------------------

const workspacePendingBuffer: PendingLocalHtmlRef[] = [];

/**
 * Stage a converted workspace HTML reference. Callers must commit with
 * `commitWorkspacePendingLocalHtml()` after the cleaned workspace/layout record
 * has been persisted; `rollbackWorkspacePendingLocalHtml()` drops the staging
 * buffer when the write failed.
 */
export function stageWorkspacePendingLocalHtml(ref: PendingLocalHtmlRef): void {
  workspacePendingBuffer.push(ref);
}

export function commitWorkspacePendingLocalHtml(): boolean {
  if (!workspacePendingBuffer.length) return true;
  const staged = workspacePendingBuffer.splice(0, workspacePendingBuffer.length);
  return enqueuePendingLocalHtml(staged);
}

export function rollbackWorkspacePendingLocalHtml(): void {
  workspacePendingBuffer.length = 0;
}

/** Build a pending ref for a workspace path (returns null for temp/read-only attachment copies). */
export function workspacePendingRef(
  path: string,
  origin: PendingLocalHtmlOrigin,
  options: { readOnlyReason?: string; source?: "local" | "remote-temp" | "mail-attachment" } = {},
): PendingLocalHtmlRef | null {
  if (!path.trim()) return null;
  const source = options.source ?? "local";
  if (source !== "local") return null;
  const docKey = documentPathKey(path);
  return {
    docKey,
    path,
    name: basename(path),
    source,
    ...(options.readOnlyReason ? { readOnlyReason: options.readOnlyReason } : {}),
    origin,
    addedAt: Date.now(),
  };
}

/** Helper for the Explorer `durableTab` filter: HTML preview tabs never persist again. */
export function isDurableFileViewer(viewer: FileViewerTabInfo | undefined): boolean {
  if (!viewer) return false;
  if (isRetiredPreviewViewer(viewer)) return false;
  return true;
}
