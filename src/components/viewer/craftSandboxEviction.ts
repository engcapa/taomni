import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { viewerHasChanges } from "../../lib/openFile/closeGuard";
import { documentProvider } from "../../lib/openFile/documentProvider";
import { useDocumentStore } from "../../stores/documentStore";
import type { FileViewerTabInfo } from "../../types";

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
  evict: () => void;
}

let maxBackgroundSandboxes = DEFAULT_MAX_BACKGROUND_CRAFT_SANDBOXES;
let idleEvictMs = DEFAULT_CRAFT_IDLE_EVICT_MS;
let seqCounter = 0;
const entries = new Map<string, CraftSandboxEntry>();
let idleTimer: ReturnType<typeof setTimeout> | null = null;
let unsubscribeStore: (() => void) | null = null;

export function isCraftSandboxViewer(viewer: FileViewerTabInfo): boolean {
  if (viewer.mode === "source" || viewer.mode === "notepad") return false;
  if (viewer.kind !== "document" && viewer.kind !== "pdf") return false;
  const isDocument = viewer.kind === "document";
  const slug = documentProvider(viewer.path, isDocument, isDocument)?.slug ?? "";
  return CRAFT_SANDBOX_SLUGS.has(slug);
}

function clearIdleTimer(): void {
  if (idleTimer !== null) {
    clearTimeout(idleTimer);
    idleTimer = null;
  }
}

function ensureStoreSubscription(): void {
  if (unsubscribeStore || entries.size === 0) return;
  unsubscribeStore = useDocumentStore.subscribe((state, prev) => {
    if (state.moduleDrafts !== prev.moduleDrafts) {
      reconcileCraftSandboxes();
    }
  });
}

function maybeReleaseStoreSubscription(): void {
  if (entries.size > 0) return;
  clearIdleTimer();
  unsubscribeStore?.();
  unsubscribeStore = null;
}

export function reconcileCraftSandboxes(now = Date.now()): void {
  clearIdleTimer();
  if (entries.size === 0) {
    maybeReleaseStoreSubscription();
    return;
  }

  const cleanInactive: CraftSandboxEntry[] = [];
  for (const entry of entries.values()) {
    if (!entry.active && !entry.isDirty()) {
      cleanInactive.push(entry);
    }
  }
  if (cleanInactive.length === 0) return;

  cleanInactive.sort((a, b) => a.lastActiveAt - b.lastActiveAt || a.seq - b.seq);

  const toEvict: CraftSandboxEntry[] = [];
  const surviving: CraftSandboxEntry[] = [];
  for (const entry of cleanInactive) {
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
    maybeReleaseStoreSubscription();
  }
}

function registerCraftSandbox(params: {
  id: string;
  active: boolean;
  isDirty: () => boolean;
  evict: () => void;
}): void {
  const now = Date.now();
  const existing = entries.get(params.id);
  if (existing) {
    const transitionedToInactive = existing.active && !params.active;
    existing.active = params.active;
    existing.isDirty = params.isDirty;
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
      evict: params.evict,
    });
  }
  ensureStoreSubscription();
  reconcileCraftSandboxes(now);
}

function unregisterCraftSandbox(id: string): void {
  if (!entries.delete(id)) return;
  reconcileCraftSandboxes();
  maybeReleaseStoreSubscription();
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
 * clean inactive Craft Office sandboxes (Word/Excel/PPT/PDF) by LRU cap and
 * idle timeout so long-lived desktop sessions do not accumulate Wasm/WebKit
 * memory in background tabs. Tabs with unsaved module drafts are never evicted.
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
  const craft = isCraftSandboxViewer(viewer);
  const id = useId();
  const [mounted, setMounted] = useState(active);
  const viewerRef = useRef(viewer);
  viewerRef.current = viewer;

  const shouldMount = active || mounted;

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
      evict: () => setMounted(false),
    });
  }, [craft, shouldMount, active, id]);

  useEffect(() => () => unregisterCraftSandbox(id), [id]);

  return shouldMount ? children : null;
}
