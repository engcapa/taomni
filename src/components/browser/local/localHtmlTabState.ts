import type { LocalHtmlHistory } from "./LocalHtmlBridge";

export type LocalHtmlDevice = "desktop" | "tablet" | "mobile";
export type LocalHtmlConsoleLevel = "log" | "info" | "warn" | "error" | "debug" | "blocked";

export interface LocalHtmlConsoleEntry {
  id: number;
  level: LocalHtmlConsoleLevel;
  message: string;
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
