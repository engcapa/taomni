/**
 * Shared browser command router (design §3.3).
 *
 * Shell menus, macOS AppKit accelerators, native key adapters (`browser://command`)
 * and in-window DOM shortcuts all funnel into `executeBrowserCommand`, so the
 * same command produces exactly one visible result. Page-focused shortcuts are
 * raised natively; chrome-focused shortcuts arrive via DOM keydown; both paths
 * normalise to this table.
 */
import { openExternalUrl } from "../sftp";
import {
  activeBrowserTab,
  applyBrowserAction,
  orderedBrowserTabs,
  runBrowserAction,
  useBrowserStore,
  type BrowserPanel,
} from "../../stores/browserStore";
import type { BrowserAction, BrowserTab } from "../ipc/browser";
import { validateWebUrl } from "./url";
import { closeCurrentBrowserWindow, detectBrowserRoute } from "./browserWindow";
import { isTauriRuntime } from "../runtime";

export const BROWSER_COMMAND_IDS = [
  "location",
  "newTab",
  "closeTab",
  "reopen",
  "nextTab",
  "previousTab",
  "selectTab",
  "back",
  "forward",
  "reload",
  "stop",
  "find",
  "bookmark",
  "downloads",
  "history",
  "bookmarks",
  "clearBrowsingData",
  "zoomIn",
  "zoomOut",
  "zoomReset",
  "localSave",
  "focusNext",
  "focusPrevious",
  "escape",
  "moveGroup",
  "moveTabDetached",
  "reattach",
  "openInSystem",
  "togglePin",
  "moveLeft",
  "moveRight",
] as const;

export type BrowserCommandId = (typeof BROWSER_COMMAND_IDS)[number];

export interface BrowserCommandOptions {
  /** Who dispatched the command (menu, shortcut, native adapter, status bar). */
  source?: string;
  tabId?: string;
  /** 1-based tab index for `selectTab`; 0 selects the last tab. */
  index?: number;
}

export type BrowserUiEvent =
  | { type: "location" }
  | { type: "find" }
  | { type: "bookmark"; tabId: string }
  | { type: "clearBrowsingData" }
  | { type: "escape" }
  | { type: "focusRegion"; direction: "next" | "previous" }
  | { type: "localSave"; tabId: string }
  | { type: "selectTab"; tabId: string };

type UiListener = (event: BrowserUiEvent) => void;
const uiListeners = new Set<UiListener>();

export function onBrowserUiEvent(listener: UiListener): () => void {
  uiListeners.add(listener);
  return () => {
    uiListeners.delete(listener);
  };
}

export function emitBrowserUiEvent(event: BrowserUiEvent): void {
  for (const listener of [...uiListeners]) listener(event);
}

export function normalizeBrowserCommand(command: string): string {
  const trimmed = command.trim();
  return trimmed.startsWith("browser.") ? trimmed.slice("browser.".length) : trimmed;
}

function findTab(tabId: string | undefined): BrowserTab | null {
  if (!tabId) return activeBrowserTab();
  return useBrowserStore.getState().snapshot?.group.tabs.find((tab) => tab.id === tabId) ?? null;
}

function selectByIndex(index: number): BrowserTab | null {
  const tabs = orderedBrowserTabs();
  if (tabs.length === 0) return null;
  const resolved = index === 0 ? tabs.length - 1 : index - 1;
  return tabs[resolved] ?? null;
}

async function selectTab(tab: BrowserTab | null): Promise<boolean> {
  if (!tab) return false;
  const state = useBrowserStore.getState();
  if (state.snapshot?.group.activeTabId === tab.id) return true;
  // Optimistic active state keeps tab switching snappy; Core's snapshot wins.
  useBrowserStore.setState((current) => {
    if (!current.snapshot) return current;
    return {
      snapshot: {
        ...current.snapshot,
        group: { ...current.snapshot.group, activeTabId: tab.id },
      },
    };
  });
  const result = await runBrowserAction({ type: "select", tabId: tab.id });
  return !!result;
}

async function zoomActive(mode: "in" | "out" | "reset"): Promise<boolean> {
  const tab = activeBrowserTab();
  if (!tab || tab.kind !== "web") return false;
  const action: BrowserAction = mode === "reset"
    ? { type: "zoom", tabId: tab.id, reset: true }
    : { type: "zoom", tabId: tab.id, delta: mode === "in" ? 1 : -1 };
  const result = await runBrowserAction(action);
  return !!result;
}

async function moveTabs(tabIds: string[], target: "detached" | "main"): Promise<boolean> {
  if (tabIds.length === 0) return false;
  const store = useBrowserStore.getState();
  if (store.status !== "ready") return false;
  store.setTransfer({ direction: target, tabIds, startedAt: Date.now() });
  try {
    const result = await applyBrowserAction({ type: "transfer.prepare", tabIds, target });
    if (!result.accepted) {
      store.setTransfer(null);
      return false;
    }
    // Keep the preparing state briefly so the tab strip can show progress.
    window.setTimeout(() => {
      if (useBrowserStore.getState().transfer?.tabIds.join(",") === tabIds.join(",")) {
        useBrowserStore.getState().setTransfer(null);
      }
    }, 700);
    if (target === "main" && detectBrowserRoute() && !isTauriRuntime()) {
      // Preview windows cannot rely on Core to close the empty shell window.
      window.setTimeout(() => {
        const tabs = useBrowserStore.getState().snapshot?.group.tabs ?? [];
        if (tabs.length === 0) void closeCurrentBrowserWindow().catch(() => undefined);
      }, 200);
    }
    return true;
  } catch {
    store.setTransfer(null);
    return false;
  }
}

async function openInSystemBrowser(tabId?: string): Promise<boolean> {
  const tab = findTab(tabId);
  const url = tab?.kind === "web" ? tab.committedUrl : null;
  if (!url) {
    useBrowserStore.getState().pushNotice({ code: "open-in-system-unavailable", tabId: tab?.id });
    return false;
  }
  if (!validateWebUrl(url).ok) {
    useBrowserStore.getState().pushNotice({ code: "open-in-system-unavailable", tabId: tab?.id });
    return false;
  }
  try {
    await openExternalUrl(url);
    return true;
  } catch {
    useBrowserStore.getState().pushNotice({ code: "open-in-system-failed", tabId: tab?.id });
    return false;
  }
}

function toggleBookmarkCommand(): boolean {
  const tab = activeBrowserTab();
  if (!tab || tab.kind !== "web" || !tab.committedUrl) return false;
  emitBrowserUiEvent({ type: "bookmark", tabId: tab.id });
  return true;
}

function openPanel(panel: Exclude<BrowserPanel, null>): boolean {
  useBrowserStore.getState().setPanel(panel);
  return true;
}

function moveActiveTab(direction: -1 | 1): boolean {
  const tabs = orderedBrowserTabs();
  const active = activeBrowserTab();
  if (!active || tabs.length < 2) return false;
  const index = tabs.findIndex((tab) => tab.id === active.id);
  const targetIndex = index + direction;
  if (index < 0 || targetIndex < 0 || targetIndex >= tabs.length) return false;
  const reordered = [...tabs];
  [reordered[index], reordered[targetIndex]] = [reordered[targetIndex], reordered[index]];
  const toIndex = reordered.findIndex((tab) => tab.id === active.id);
  void runBrowserAction({ type: "move", tabId: active.id, toIndex });
  return true;
}

function commandNeedsReady(command: string): boolean {
  if (command === "location") return true;
  return useBrowserStore.getState().status === "ready";
}

/**
 * Execute one browser-context command. Returns true when the command was
 * handled by the browser (so the shell can consume the key event).
 */
export async function executeBrowserCommand(
  command: string,
  options: BrowserCommandOptions = {},
): Promise<boolean> {
  const normalized = normalizeBrowserCommand(command);
  const colonIndex = normalized.indexOf(":");
  const base = colonIndex >= 0 ? normalized.slice(0, colonIndex) : normalized;
  const suffix = colonIndex >= 0 ? normalized.slice(colonIndex + 1) : "";

  if (!commandNeedsReady(base)) return false;
  if (useBrowserStore.getState().status === "mounting" && base !== "location") return false;

  switch (base) {
    case "location":
      emitBrowserUiEvent({ type: "location" });
      return true;
    case "find":
      if (activeBrowserTab()?.kind === "local") return false;
      emitBrowserUiEvent({ type: "find" });
      return true;
    case "newTab": {
      const result = await runBrowserAction({ type: "create", active: true });
      return !!result;
    }
    case "closeTab": {
      const tab = findTab(options.tabId);
      if (!tab) return false;
      const result = await runBrowserAction({ type: "close", tabId: tab.id });
      return !!result;
    }
    case "reopen": {
      const result = await runBrowserAction({ type: "reopen" });
      return !!result;
    }
    case "nextTab":
    case "previousTab": {
      const tabs = orderedBrowserTabs();
      if (tabs.length < 2) return false;
      const active = activeBrowserTab();
      const index = active ? tabs.findIndex((tab) => tab.id === active.id) : 0;
      const step = base === "nextTab" ? 1 : -1;
      const next = tabs[(index + step + tabs.length) % tabs.length];
      return selectTab(next);
    }
    case "selectTab": {
      let target: BrowserTab | null = null;
      if (suffix) {
        const parsed = Number(suffix);
        if (!Number.isInteger(parsed) || parsed < 0 || parsed > 9) return false;
        target = selectByIndex(parsed);
      } else if (typeof options.index === "number") {
        target = selectByIndex(options.index);
      } else if (options.tabId) {
        target = findTab(options.tabId);
      }
      return selectTab(target);
    }
    case "back": {
      const tab = activeBrowserTab();
      if (!tab || tab.kind !== "web" || !tab.canGoBack) return false;
      return !!(await runBrowserAction({ type: "back", tabId: tab.id }));
    }
    case "forward": {
      const tab = activeBrowserTab();
      if (!tab || tab.kind !== "web" || !tab.canGoForward) return false;
      return !!(await runBrowserAction({ type: "forward", tabId: tab.id }));
    }
    case "reload": {
      const tab = activeBrowserTab();
      if (!tab || tab.kind !== "web") return false;
      return !!(await runBrowserAction({ type: "reload", tabId: tab.id }));
    }
    case "stop": {
      const tab = activeBrowserTab();
      if (!tab || tab.kind !== "web" || tab.phase !== "loading") return false;
      return !!(await runBrowserAction({ type: "stop", tabId: tab.id }));
    }
    case "bookmark":
      return toggleBookmarkCommand();
    case "downloads": {
      const store = useBrowserStore.getState();
      store.togglePanel("downloads");
      return true;
    }
    case "history":
      return openPanel("history");
    case "bookmarks":
      return openPanel("bookmarks");
    case "clearBrowsingData": {
      useBrowserStore.getState().setClearDialogOpen(true);
      return true;
    }
    case "zoomIn":
      return zoomActive("in");
    case "zoomOut":
      return zoomActive("out");
    case "zoomReset":
      return zoomActive("reset");
    case "localSave": {
      const tab = activeBrowserTab();
      if (!tab || tab.kind !== "local" || !tab.local) return false;
      if (tab.local.readOnlyReason || tab.local.needsOpen || tab.local.path === "") return false;
      emitBrowserUiEvent({ type: "localSave", tabId: tab.id });
      return true;
    }
    case "focusNext":
    case "focusPrevious":
      emitBrowserUiEvent({ type: "focusRegion", direction: base === "focusNext" ? "next" : "previous" });
      return true;
    case "escape":
      emitBrowserUiEvent({ type: "escape" });
      return true;
    case "moveGroup": {
      const tabs = orderedBrowserTabs();
      if (tabs.length === 0) return false;
      return moveTabs(tabs.map((tab) => tab.id), "detached");
    }
    case "moveTabDetached": {
      const tab = findTab(options.tabId);
      if (!tab) return false;
      return moveTabs([tab.id], "detached");
    }
    case "reattach": {
      const tabs = orderedBrowserTabs();
      if (tabs.length === 0) return false;
      return moveTabs(tabs.map((tab) => tab.id), "main");
    }
    case "openInSystem":
      return openInSystemBrowser(options.tabId);
    case "togglePin": {
      const tab = findTab(options.tabId);
      if (!tab) return false;
      return !!(await runBrowserAction({ type: "pin", tabId: tab.id, pinned: !tab.pinned }));
    }
    case "moveLeft":
      return moveActiveTab(-1);
    case "moveRight":
      return moveActiveTab(1);
    default:
      return false;
  }
}

/** Read the active web tab's committed URL when it is safe to share. */
export function activeCommittedUrl(): string | null {
  const tab = activeBrowserTab();
  return tab?.kind === "web" ? tab.committedUrl : null;
}
