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
/* Cross-window address draft handoff (in-memory, never persisted).      */
/* ------------------------------------------------------------------ */

interface PendingAddressDraft {
  text: string;
  expiresAt: number;
  sourceWindow?: string;
  sourceGroupId?: string;
}

export interface AddressDraftSourceContext {
  windowLabel?: string | null;
  groupId?: string | null;
}

let addressDraftSourceProvider: (() => AddressDraftSourceContext) | null = null;

export function setAddressDraftSourceProvider(provider: (() => AddressDraftSourceContext) | null): void {
  addressDraftSourceProvider = provider;
}

// Renderer instances can reload independently; keep this short-lived,
// non-persistent handoff on the shared process global so module-cache resets
// (and the Core-hosted equivalent) do not lose the stashed text. Never write
// address text to localStorage, logs, checkpoints or history.
const ADDRESS_DRAFT_GLOBAL_KEY = "__taomniBrowserAddressDraftsV1";
type AddressDraftMap = Map<string, PendingAddressDraft>;
function pendingDraftMap(): AddressDraftMap {
  const holder = globalThis as unknown as Record<string, unknown>;
  let map = holder[ADDRESS_DRAFT_GLOBAL_KEY] as AddressDraftMap | undefined;
  if (!(map instanceof Map)) {
    map = new Map<string, PendingAddressDraft>();
    holder[ADDRESS_DRAFT_GLOBAL_KEY] = map;
  }
  return map;
}
const pendingAddressDrafts = {
  get(tabId: string) { return pendingDraftMap().get(tabId); },
  set(tabId: string, entry: PendingAddressDraft) { pendingDraftMap().set(tabId, entry); },
  delete(tabId: string) { return pendingDraftMap().delete(tabId); },
  clear() { pendingDraftMap().clear(); },
  [Symbol.iterator]() { return pendingDraftMap()[Symbol.iterator](); },
};

function prunePendingAddressDrafts(): void {
  const now = Date.now();
  for (const [tabId, entry] of pendingAddressDrafts) {
    if (entry.expiresAt <= now) pendingAddressDrafts.delete(tabId);
  }
}

/** Keep an uncommitted address only in memory for a pending transfer. */
export function stashAddressDraftsForTransfer(drafts: Readonly<Record<string, string | undefined>>): void {
  prunePendingAddressDrafts();
  const expiresAt = Date.now() + TRANSFER_TTL_MS;
  const source = addressDraftSourceProvider?.();
  for (const [tabId, text] of Object.entries(drafts)) {
    if (typeof text !== "string" || text.length === 0 || text.length > 4096) continue;
    pendingAddressDrafts.set(tabId, {
      text,
      expiresAt,
      ...(source?.windowLabel ? { sourceWindow: source.windowLabel } : {}),
      ...(source?.groupId ? { sourceGroupId: source.groupId } : {}),
    });
  }
}

/**
 * Consume handed-off address text once when the destination window first
 * receives the moved tab. A snapshot already owning a draft keeps it.
 */
export function peekOrTakeAddressDraftForTransfer(
  tabId: string,
  alreadyOwned: boolean,
  destination?: { windowLabel?: string | null; groupId?: string | null },
): string | null {
  prunePendingAddressDrafts();
  const entry = pendingAddressDrafts.get(tabId);
  if (!entry) return null;
  // The source window (including after a refresh/re-lease of the same window)
  // can never claim the draft; only a different destination may take it.
  const sourceDestination = Boolean(destination && (
    (entry.sourceGroupId && destination.groupId === entry.sourceGroupId)
    || (
      entry.sourceWindow
      && destination.windowLabel === entry.sourceWindow
      && (!entry.sourceGroupId || !destination.groupId || destination.groupId === entry.sourceGroupId)
    )
  ));
  if (sourceDestination) return null;
  // A destination that already has newer user input wins; consume the stale
  // handoff so it cannot overwrite that input later.
  if (alreadyOwned) {
    if (destination) pendingAddressDrafts.delete(tabId);
    return null;
  }
  pendingAddressDrafts.delete(tabId);
  return entry.text;
}

/** Drop stashed drafts when a transfer is rejected/cancelled/rolled back. */
export function clearAddressDraftTransfer(tabIds: readonly string[]): void {
  for (const tabId of tabIds) pendingAddressDrafts.delete(tabId);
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
    pendingAddressDrafts.clear();
    if (typeof localStorage !== "undefined") {
      localStorage.removeItem(TRANSFER_STATE_KEY);
      localStorage.removeItem("taomni.browser.addressDraftTransfer.v1");
    }
  } catch {
    /* ignore */
  }
}
