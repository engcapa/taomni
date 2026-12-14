import { createElement, useEffect, useId, useRef, useState, type ReactNode } from "react";
import { viewerHasChanges } from "../../lib/openFile/closeGuard";
import { documentProvider } from "../../lib/openFile/documentProvider";
import { useDocumentStore } from "../../stores/documentStore";
import type { FileViewerTabInfo } from "../../types";
import {
  CraftDocumentHostContext,
  isCraftDocumentProtected,
  moduleDocumentSessionKey,
  registerDocumentHost,
  subscribeModuleDocumentSessions,
  unregisterDocumentHost,
} from "./useModuleDocumentEditOwner";

export const CRAFT_SANDBOX_SLUGS = new Set([
  "taoffice-word",
  "taoffice-excel",
  "taoffice-ppt",
  "taoffice-pdf",
]);

/** Keep at most this many clean inactive Craft sandboxes warm in background. */
export const DEFAULT_MAX_BACKGROUND_CRAFT_SANDBOXES = 2;
/** Evict clean inactive Craft sandboxes after this idle duration (ms). */
export const DEFAULT_CRAFT_IDLE_EVICT_MS = 5 * 60 * 1000;

interface CraftSandboxEntry {
  id: string;
  active: boolean;
  lastActiveAt: number;
  seq: number;
  isDirty: () => boolean;
  isProtected: () => boolean;
  evict: () => void;
}

let maxBackgroundSandboxes = DEFAULT_MAX_BACKGROUND_CRAFT_SANDBOXES;
let idleEvictMs = DEFAULT_CRAFT_IDLE_EVICT_MS;
let seqCounter = 0;
const entries = new Map<string, CraftSandboxEntry>();
let idleTimer: ReturnType<typeof setTimeout> | null = null;
let unsubscribeStore: (() => void) | null = null;
let unsubscribeSessions: (() => void) | null = null;
let reconcileScheduled = false;

export function craftSandboxSlug(viewer: FileViewerTabInfo): string {
  if (viewer.mode === "source" || viewer.mode === "notepad") return "";
  if (viewer.kind !== "document" && viewer.kind !== "pdf") return "";
  const isDocument = viewer.kind === "document";
  const slug = documentProvider(viewer.path, isDocument, isDocument)?.slug ?? "";
  return CRAFT_SANDBOX_SLUGS.has(slug) ? slug : "";
}

export function isCraftSandboxViewer(viewer: FileViewerTabInfo): boolean {
  return craftSandboxSlug(viewer) !== "";
}

function clearIdleTimer(): void {
  if (idleTimer !== null) {
    clearTimeout(idleTimer);
    idleTimer = null;
  }
}

function ensureSubscriptions(): void {
  if (entries.size === 0) return;
  if (!unsubscribeStore) {
    unsubscribeStore = useDocumentStore.subscribe((state, prev) => {
      if (state.moduleDrafts !== prev.moduleDrafts) {
        scheduleReconcile();
      }
    });
  }
  if (!unsubscribeSessions) {
    unsubscribeSessions = subscribeModuleDocumentSessions(() => {
      scheduleReconcile();
    });
  }
}

function maybeReleaseSubscriptions(): void {
  if (entries.size > 0) return;
  clearIdleTimer();
  unsubscribeStore?.();
  unsubscribeStore = null;
  unsubscribeSessions?.();
  unsubscribeSessions = null;
}

function scheduleReconcile(): void {
  if (reconcileScheduled) return;
  reconcileScheduled = true;
  queueMicrotask(() => {
    reconcileScheduled = false;
    reconcileCraftSandboxes();
  });
}

export function reconcileCraftSandboxes(now = Date.now()): void {
  clearIdleTimer();
  if (entries.size === 0) {
    maybeReleaseSubscriptions();
    return;
  }

  const evictableInactive: CraftSandboxEntry[] = [];
  for (const entry of entries.values()) {
    // Re-check visibility, dirty drafts, and session-level protection right before evicting.
    if (!entry.active && !entry.isDirty() && !entry.isProtected()) {
      evictableInactive.push(entry);
    }
  }
  if (evictableInactive.length === 0) return;

  evictableInactive.sort((a, b) => a.lastActiveAt - b.lastActiveAt || a.seq - b.seq);

  const toEvict: CraftSandboxEntry[] = [];
  const surviving: CraftSandboxEntry[] = [];
  for (const entry of evictableInactive) {
    if (now - entry.lastActiveAt >= idleEvictMs) {
      toEvict.push(entry);
    } else {
      surviving.push(entry);
    }
  }

  while (surviving.length > maxBackgroundSandboxes) {
    const oldest = surviving.shift();
    if (oldest) toEvict.push(oldest);
  }

  for (const entry of toEvict) {
    entries.delete(entry.id);
  }
  for (const entry of toEvict) {
    entry.evict();
  }

  if (surviving.length > 0) {
    const nextExpiry = surviving[0].lastActiveAt + idleEvictMs;
    idleTimer = setTimeout(() => {
      idleTimer = null;
      reconcileCraftSandboxes();
    }, Math.max(0, nextExpiry - now));
  } else {
    maybeReleaseSubscriptions();
  }
}

function registerCraftSandbox(params: {
  id: string;
  active: boolean;
  isDirty: () => boolean;
  isProtected: () => boolean;
  evict: () => void;
}): void {
  const now = Date.now();
  const existing = entries.get(params.id);
  if (existing) {
    const transitionedToInactive = existing.active && !params.active;
    existing.active = params.active;
    existing.isDirty = params.isDirty;
    existing.isProtected = params.isProtected;
    existing.evict = params.evict;
    if (params.active || transitionedToInactive) {
      existing.lastActiveAt = now;
      existing.seq = ++seqCounter;
    }
  } else {
    entries.set(params.id, {
      id: params.id,
      active: params.active,
      lastActiveAt: now,
      seq: ++seqCounter,
      isDirty: params.isDirty,
      isProtected: params.isProtected,
      evict: params.evict,
    });
  }
  ensureSubscriptions();
  scheduleReconcile();
}

function unregisterCraftSandbox(id: string): void {
  if (!entries.delete(id)) return;
  if (entries.size === 0) {
    maybeReleaseSubscriptions();
    return;
  }
  scheduleReconcile();
}

export function configureCraftSandboxEvictionForTests(options: {
  maxBackground?: number;
  idleMs?: number;
}): void {
  if (typeof options.maxBackground === "number") {
    maxBackgroundSandboxes = Math.max(0, options.maxBackground);
  }
  if (typeof options.idleMs === "number") {
    idleEvictMs = Math.max(1, options.idleMs);
  }
}

export function resetCraftSandboxEvictionForTests(): void {
  clearIdleTimer();
  unsubscribeStore?.();
  unsubscribeStore = null;
  unsubscribeSessions?.();
  unsubscribeSessions = null;
  reconcileScheduled = false;
  entries.clear();
  seqCounter = 0;
  maxBackgroundSandboxes = DEFAULT_MAX_BACKGROUND_CRAFT_SANDBOXES;
  idleEvictMs = DEFAULT_CRAFT_IDLE_EVICT_MS;
}

export function getMountedCraftSandboxCountForTests(): number {
  return entries.size;
}

/**
 * Mounts document viewers on first visit (matching OnFirstVisit) and evicts
 * clean unprotected inactive Craft Office sandboxes (Word/Excel/PPT/PDF) by
 * coalesced LRU cap and idle timeout so tab-switch effect ordering never
 * evicts the newly activated target or transfers write ownership.
 */
export function CraftSandboxHost({
  viewer,
  active,
  children,
}: {
  viewer: FileViewerTabInfo;
  active: boolean;
  children: ReactNode;
}) {
  const slug = craftSandboxSlug(viewer);
  const craft = slug !== "";
  const id = useId();
  const [mounted, setMounted] = useState(active);
  const viewerRef = useRef(viewer);
  viewerRef.current = viewer;

  const shouldMount = active || mounted;

  useEffect(() => {
    if (!craft) return;
    const key = moduleDocumentSessionKey(viewer.path, slug);
    const eligible = !viewer.readOnlyReason && (!viewer.source || viewer.source === "local");
    registerDocumentHost(key, id, eligible);
    return () => {
      unregisterDocumentHost(key, id);
    };
  }, [craft, id, slug, viewer.path, viewer.readOnlyReason, viewer.source]);

  useEffect(() => {
    if (active && !mounted) {
      setMounted(true);
    }
  }, [active, mounted]);

  useEffect(() => {
    if (!craft || !shouldMount) {
      unregisterCraftSandbox(id);
      return;
    }
    registerCraftSandbox({
      id,
      active,
      isDirty: () => viewerHasChanges(viewerRef.current, useDocumentStore.getState()),
      isProtected: () => isCraftDocumentProtected(viewerRef.current.path, slug, id),
      evict: () => setMounted(false),
    });
  }, [craft, shouldMount, active, id, slug]);

  useEffect(() => () => unregisterCraftSandbox(id), [id]);

  return createElement(
    CraftDocumentHostContext.Provider,
    { value: craft ? id : null },
    shouldMount ? children : null,
  );
}
