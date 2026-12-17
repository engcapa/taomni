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
import { documentPathKey } from "../openFile/pathIdentity";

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
  /** Token identity of the last rendered preview session; console resets when it changes. */
  lastToken: string;
}

export const HTML_ZOOM_VALUES = [50, 67, 75, 90, 100, 110, 125, 150, 175, 200] as const;
export const HTML_CONSOLE_LIMIT = 300;
const MAX_TRACKED_TABS = 64;

export function defaultLocalHtmlUiState(): LocalHtmlTabUiState {
  return { device: "desktop", zoom: 100, split: false, showConsole: false, consoleEntries: [], history: { entries: [], index: -1 }, lastToken: "" };
}

const states = new Map<string, LocalHtmlTabUiState>();

/**
 * Per-tab view state survives switching tabs (the browser surface may unmount
 * the inactive pane). History only keeps approved in-root routes; tokens and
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
  states.set(tabId, {
    ...state,
    consoleEntries: state.consoleEntries.slice(-HTML_CONSOLE_LIMIT),
    history: { entries: state.history.entries.slice(-100), index: state.history.index },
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
}

const DEVICES: readonly LocalHtmlDevice[] = ["desktop", "tablet", "mobile"];

function validZoom(value: unknown): value is number {
  return typeof value === "number" && (HTML_ZOOM_VALUES as readonly number[]).includes(value);
}

function readTransferMap(): Record<string, TransferableUiState> {
  try {
    if (typeof localStorage === "undefined") return readableEmpty();
    const raw = localStorage.getItem(TRANSFER_STATE_KEY);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    const result: Record<string, TransferableUiState> = {};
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
        || entry.expiresAt <= now
      ) {
        continue;
      }
      result[tabId] = {
        device: entry.device as LocalHtmlDevice,
        zoom: entry.zoom,
        split: entry.split,
        showConsole: entry.showConsole,
        expiresAt: entry.expiresAt,
      };
    }
    return result;
  } catch {
    return {};
  }
}

function readableEmpty(): Record<string, TransferableUiState> {
  return {};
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
export function stashLocalHtmlTransferUiState(tabIds: readonly string[]): void {
  if (tabIds.length === 0) return;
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
    };
    changed = true;
  }
  if (changed) writeTransferMap(map);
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
/* Cross-window address draft handoff (transient text only).             */
/* ------------------------------------------------------------------ */

const ADDRESS_DRAFT_KEY = "taomni.browser.addressDraftTransfer.v1";

interface StoredAddressDraft {
  text: string;
  expiresAt: number;
}

function readAddressDraftMap(): Record<string, StoredAddressDraft> {
  try {
    if (typeof localStorage === "undefined") return {};
    const raw = localStorage.getItem(ADDRESS_DRAFT_KEY);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    const result: Record<string, StoredAddressDraft> = {};
    const now = Date.now();
    for (const [tabId, value] of Object.entries(parsed as Record<string, unknown>)) {
      if (!tabId || !value || typeof value !== "object") continue;
      const entry = value as Partial<StoredAddressDraft>;
      if (typeof entry.text !== "string" || entry.text.length === 0 || entry.text.length > 4096) continue;
      if (typeof entry.expiresAt !== "number" || entry.expiresAt <= now) continue;
      result[tabId] = { text: entry.text, expiresAt: entry.expiresAt };
    }
    return result;
  } catch {
    return {};
  }
}

function writeAddressDraftMap(map: Record<string, StoredAddressDraft>): void {
  try {
    if (typeof localStorage === "undefined") return;
    if (Object.keys(map).length === 0) localStorage.removeItem(ADDRESS_DRAFT_KEY);
    else localStorage.setItem(ADDRESS_DRAFT_KEY, JSON.stringify(map));
  } catch {
    /* storage unavailable: draft stays in its owning window */
  }
}

/** Stash uncommitted address text only for tabs being moved. */
export function stashAddressDraftsForTransfer(drafts: Readonly<Record<string, string | undefined>>): void {
  const entries = Object.entries(drafts).filter(([, text]) => typeof text === "string" && text.length > 0);
  if (entries.length === 0) return;
  const map = readAddressDraftMap();
  const expiresAt = Date.now() + TRANSFER_TTL_MS;
  for (const [tabId, text] of entries) {
    map[tabId] = { text: text as string, expiresAt };
  }
  writeAddressDraftMap(map);
}

/** Consume handed-off address text once in an approved target window. */
export function takeAddressDraftForTransfer(tabId: string): string | null {
  const map = readAddressDraftMap();
  const entry = map[tabId];
  if (!entry) return null;
  delete map[tabId];
  writeAddressDraftMap(map);
  return entry.text;
}

/** Drop stashed drafts when a transfer is rejected/cancelled/rolled back. */
export function clearAddressDraftTransfer(tabIds: readonly string[]): void {
  if (tabIds.length === 0) return;
  const map = readAddressDraftMap();
  let changed = false;
  for (const tabId of tabIds) {
    if (map[tabId]) {
      delete map[tabId];
      changed = true;
    }
  }
  if (changed) writeAddressDraftMap(map);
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
  for (const tab of tabs) {
    retainedTabs.set(tab.id, { key: documentPathKey(tab.path), expiresAt });
  }
  return () => {
    for (const tab of tabs) {
      const current = retainedTabs.get(tab.id);
      if (current && current.key === documentPathKey(tab.path)) retainedTabs.delete(tab.id);
    }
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
      localStorage.removeItem(ADDRESS_DRAFT_KEY);
    }
  } catch {
    /* ignore */
  }
}
