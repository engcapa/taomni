/**
 * Per-tab local HTML UI state and cross-window transfer handoff.
 *
 * Device, zoom, split and console visibility are frontend-owned view state.
 * They survive tab switches in memory and follow a transferred local tab to
 * its new window through a short-lived, validated localStorage entry. Preview
 * tokens, grants, console output and navigation history are never handed off.
 *
 * The same module tracks local tabs whose temporary source copy must remain
 * alive while a transfer commits, so the source window does not delete files
 * the target window still needs.
 */
import { documentPathKey } from "./pathIdentity";

export type LocalHtmlDevice = "desktop" | "tablet" | "mobile";
export type LocalHtmlConsoleLevel = "log" | "info" | "warn" | "error" | "debug" | "blocked";

export interface LocalHtmlConsoleEntry {
  id: number;
  level: LocalHtmlConsoleLevel;
  message: string;
}

export interface LocalHtmlHistory {
  entries: string[];
  index: number;
}

export interface LocalHtmlTabUiState {
  device: LocalHtmlDevice;
  zoom: number;
  split: boolean;
  showConsole: boolean;
  consoleEntries: LocalHtmlConsoleEntry[];
  history: LocalHtmlHistory;
  /** Only the owner-validated generation survives a same-window tab switch. */
  lastGeneration: number;
}

export const HTML_ZOOM_VALUES = [50, 67, 75, 90, 100, 110, 125, 150, 175, 200] as const;
export const HTML_CONSOLE_LIMIT = 300;
const MAX_TRACKED_TABS = 64;

export function defaultLocalHtmlUiState(): LocalHtmlTabUiState {
  return { device: "desktop", zoom: 100, split: false, showConsole: false, consoleEntries: [], history: { entries: [], index: -1 }, lastGeneration: 0 };
}

const states = new Map<string, LocalHtmlTabUiState>();

/**
 * Per-tab view state survives switching tabs (the workspace may unmount
 * the inactive pane). History only keeps approved in-root routes. Tokens and
 * grants are never stored here.
 */
export function loadLocalHtmlUiState(tabId: string): LocalHtmlTabUiState {
  const existing = states.get(tabId);
  if (existing) {
    // Refresh LRU position.
    states.delete(tabId);
    states.set(tabId, existing);
    return { ...existing, consoleEntries: [...existing.consoleEntries], history: { ...existing.history, entries: [...existing.history.entries] } };
  }
  const fresh = defaultLocalHtmlUiState();
  const transferred = takeLocalHtmlTransferUiState(tabId);
  if (transferred) {
    fresh.device = transferred.device;
    fresh.zoom = transferred.zoom;
    fresh.split = transferred.split;
    fresh.showConsole = transferred.showConsole;
  }
  states.set(tabId, fresh);
  if (states.size > MAX_TRACKED_TABS) {
    const oldest = states.keys().next().value;
    if (oldest !== undefined && oldest !== tabId) states.delete(oldest);
  }
  return { ...fresh, consoleEntries: [], history: { entries: [], index: -1 } };
}

export function saveLocalHtmlUiState(tabId: string, state: LocalHtmlTabUiState): void {
  const { entries, index } = state.history;
  // Retain the selected route even if the user has gone back before a save.
  const start = Math.max(0, Math.min(index, entries.length - 100));
  states.set(tabId, {
    device: state.device, zoom: state.zoom, split: state.split, showConsole: state.showConsole,
    lastGeneration: state.lastGeneration,
    consoleEntries: state.consoleEntries.slice(-HTML_CONSOLE_LIMIT),
    history: { entries: entries.slice(start, start + 100), index: index - start },
  });
}

export function updateLocalHtmlDevice(tabId: string, device: LocalHtmlDevice): void {
  const state = states.get(tabId);
  if (state) states.set(tabId, { ...state, device });
}

/** Clear recorded console lines for a tab (refresh, revoke, close). */
export function clearLocalHtmlConsole(tabId: string): void {
  const state = states.get(tabId);
  if (state) states.set(tabId, { ...state, consoleEntries: [] });
}

export function appendLocalHtmlConsole(tabId: string, entry: LocalHtmlConsoleEntry): LocalHtmlTabUiState {
  const state = loadLocalHtmlUiState(tabId);
  const next = { ...state, consoleEntries: [...state.consoleEntries, entry].slice(-HTML_CONSOLE_LIMIT) };
  saveLocalHtmlUiState(tabId, next);
  return next;
}

export function resetLocalHtmlTabUiState(tabId?: string): void {
  if (tabId === undefined) states.clear();
  else states.delete(tabId);
}

/* ------------------------------------------------------------------ */
/* Cross-window transfer handoff (view state only, no credentials).      */
/* ------------------------------------------------------------------ */

const TRANSFER_STATE_KEY = "taomni.browser.localHtmlTransfer.v1";
const TRANSFER_TTL_MS = 30_000;

interface TransferableUiState {
  device: LocalHtmlDevice;
  zoom: number;
  split: boolean;
  showConsole: boolean;
  expiresAt: number;
  handoffId?: string;
}

const DEVICES: readonly LocalHtmlDevice[] = ["desktop", "tablet", "mobile"];

function validZoom(value: unknown): value is number {
  return typeof value === "number" && (HTML_ZOOM_VALUES as readonly number[]).includes(value);
}

function readTransferMap(): Record<string, TransferableUiState> {
  try {
    if (typeof localStorage === "undefined") return readableEmpty();
    const raw = localStorage.getItem(TRANSFER_STATE_KEY);
    if (!raw) return readableEmpty();
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return readableEmpty();
    const result = readableEmpty();
    const now = Date.now();
    for (const [tabId, value] of Object.entries(parsed as Record<string, unknown>)) {
      if (!tabId || !value || typeof value !== "object") continue;
      const entry = value as Partial<TransferableUiState>;
      if (
        !DEVICES.includes(entry.device as LocalHtmlDevice)
        || !validZoom(entry.zoom)
        || typeof entry.split !== "boolean"
        || typeof entry.showConsole !== "boolean"
        || typeof entry.expiresAt !== "number"
        || !Number.isSafeInteger(entry.expiresAt)
        || entry.expiresAt <= now || entry.expiresAt > now + TRANSFER_TTL_MS
        || (entry.handoffId !== undefined && (typeof entry.handoffId !== "string" || !/^[a-f0-9-]{36}$/.test(entry.handoffId)))
      ) {
        continue;
      }
      result[tabId] = {
        device: entry.device as LocalHtmlDevice,
        zoom: entry.zoom,
        split: entry.split,
        showConsole: entry.showConsole,
        expiresAt: entry.expiresAt,
        handoffId: entry.handoffId,
      };
    }
    return result;
  } catch {
    return readableEmpty();
  }
}

function readableEmpty(): Record<string, TransferableUiState> {
  return Object.create(null) as Record<string, TransferableUiState>;
}

function writeTransferMap(map: Record<string, TransferableUiState>): void {
  try {
    if (typeof localStorage === "undefined") return;
    if (Object.keys(map).length === 0) localStorage.removeItem(TRANSFER_STATE_KEY);
    else localStorage.setItem(TRANSFER_STATE_KEY, JSON.stringify(map));
  } catch {
    /* storage unavailable: transfer proceeds without view-state handoff */
  }
}

/** Snapshot view state for local tabs that are about to move to another window. */
export function stashLocalHtmlTransferUiState(tabIds: readonly string[]): () => void {
  if (tabIds.length === 0) return () => undefined;
  const handoffId = crypto.randomUUID();
  const map = readTransferMap();
  const expiresAt = Date.now() + TRANSFER_TTL_MS;
  let changed = false;
  for (const tabId of tabIds) {
    const state = states.get(tabId);
    if (!state) continue;
    map[tabId] = {
      device: state.device,
      zoom: state.zoom,
      split: state.split,
      showConsole: state.showConsole,
      expiresAt,
      handoffId,
    };
    changed = true;
  }
  if (changed) writeTransferMap(map);
  return () => {
    if (!changed) return;
    changed = false;
    const current = readTransferMap();
    let removed = false;
    for (const [id, entry] of Object.entries(current)) {
      if (entry.handoffId === handoffId) {
        delete current[id];
        removed = true;
      }
    }
    if (removed) writeTransferMap(current);
  };
}

/** Consume handed-off view state once in the target window. */
export function takeLocalHtmlTransferUiState(tabId: string): Pick<LocalHtmlTabUiState, "device" | "zoom" | "split" | "showConsole"> | null {
  const map = readTransferMap();
  const entry = map[tabId];
  if (!entry) return null;
  delete map[tabId];
  writeTransferMap(map);
  return { device: entry.device, zoom: entry.zoom, split: entry.split, showConsole: entry.showConsole };
}


/* ------------------------------------------------------------------ */
/* Temporary-source retention during transfer.                           */
/* ------------------------------------------------------------------ */

const RETAINED_TTL_MS = 60_000;
const retainedTabs = new Map<string, { key: string; expiresAt: number }>();

function pruneRetained(): void {
  const now = Date.now();
  for (const [tabId, entry] of retainedTabs) {
    if (entry.expiresAt <= now) retainedTabs.delete(tabId);
  }
}

/**
 * Keep temporary source copies and read-only drafts alive while a transfer
 * commits. Returns a cleanup used when the transfer fails before commit.
 */
export function retainLocalHtmlForTransfer(tabs: readonly { id: string; path: string }[]): () => void {
  pruneRetained();
  const expiresAt = Date.now() + RETAINED_TTL_MS;
  const owned = tabs.map(({ id, path }) => {
    const record = { key: documentPathKey(path), expiresAt };
    retainedTabs.set(id, record);
    return { id, record };
  });
  return () => {
    for (const { id, record } of owned) {
      if (retainedTabs.get(id) === record) retainedTabs.delete(id);
    }
  };
}

/** Both transfer entry points arm file retention and view state before the
 * native move. A refusal releases only the exact attempt that was rejected.
 */
export function prepareLocalHtmlTransfer(tabs: readonly { id: string; path: string }[]): () => void {
  const clearView = stashLocalHtmlTransferUiState(tabs.map(({ id }) => id));
  const release = retainLocalHtmlForTransfer(tabs);
  return () => {
    release();
    clearView();
  };
}

/** Consume retention for a tab that is unmounting after a transfer. */
export function consumeLocalHtmlTransferRetention(tabId: string, path: string): boolean {
  pruneRetained();
  const current = retainedTabs.get(tabId);
  if (!current || current.key !== documentPathKey(path)) return false;
  retainedTabs.delete(tabId);
  return true;
}

/** Test hook: clear in-memory view state, handoff stash and retention. */
export function resetLocalHtmlTransferStateForTests(): void {
  states.clear();
  retainedTabs.clear();
  try {
    if (typeof localStorage !== "undefined") {
      localStorage.removeItem(TRANSFER_STATE_KEY);
    }
  } catch {
    /* ignore */
  }
}
