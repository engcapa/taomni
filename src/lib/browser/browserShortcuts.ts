/**
 * Browser keyboard composer (design §3.3).
 *
 * DOM shortcuts are matched in capture phase so shell-level zoom/guard handlers
 * cannot also act, while editable inputs keep their own editing keys, IME
 * composition, AltGr and Option word movement. Native page-focused shortcuts
 * arrive as `browser://command` events and share the same router; a short
 * cross-source debounce avoids double dispatch when a menu accelerator and a
 * WebView key event both fire.
 */
import { listenBrowserCommands } from "../ipc/browser";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { getAppPlatform } from "../runtime";
import { executeBrowserCommand, normalizeBrowserCommand, type BrowserCommandOptions } from "./browserCommands";

export type BrowserShortcutPlatform = "macos" | "windows" | "linux" | "unknown";

export interface BrowserShortcutInput {
  key: string;
  code?: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  isComposing?: boolean;
  keyCode?: number;
  location?: number;
  repeat?: boolean;
  /** True when the event target is an editable field, editor or contenteditable. */
  editable?: boolean;
  /** True while a modal dialog, menu or popover owns the keyboard. */
  layerOpen?: boolean;
  platform?: BrowserShortcutPlatform;
}

export interface BrowserShortcutMatch {
  command: string;
  /** Escape/back/forward over an editable field must stay with the input. */
  allowInEditable: boolean;
}

const EDITABLE_SELECTOR = [
  "input",
  "textarea",
  "select",
  "[contenteditable]:not([contenteditable='false'])",
  ".cm-editor",
  ".cm-content",
  ".monaco-editor",
].join(",");

const LAYER_SELECTOR = [
  "[data-taomni-context-menu]",
  '[role="menu"]',
  '[role="dialog"]',
  '[role="alertdialog"]',
  '[aria-modal="true"]',
  "dialog[open]",
  ".taomni-modal",
].join(",");

export function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  if (target.closest(EDITABLE_SELECTOR)) return true;
  const active = target.ownerDocument?.activeElement;
  return active instanceof Element && active !== target && !!active.closest(EDITABLE_SELECTOR);
}

export function isLayerOpen(target: EventTarget | null = null, doc: Document = document): boolean {
  if (target instanceof Element && target.closest(LAYER_SELECTOR)) return true;
  const dialogs = Array.from(doc.querySelectorAll(LAYER_SELECTOR));
  return dialogs.some((node) => {
    if (!(node instanceof HTMLElement)) return false;
    if (node.closest("[data-browser-ignore-occlusion]")) return false;
    return node.getClientRects().length > 0;
  });
}

function primaryModifier(input: BrowserShortcutInput, platform: BrowserShortcutPlatform): boolean {
  return platform === "macos" ? input.metaKey : input.ctrlKey;
}

/** Shortcut table shared by DOM keydown and tests. Pure and platform-aware. */
export function resolveBrowserShortcut(input: BrowserShortcutInput): BrowserShortcutMatch | null {
  if (input.isComposing || input.keyCode === 229) return null;
  if (input.layerOpen) return null;
  const platform = input.platform ?? getAppPlatform();
  const key = input.key.toLowerCase();
  const code = input.code ?? "";
  const primary = primaryModifier(input, platform);
  // AltGr arrives as Ctrl+Alt on many layouts; never treat it as a shortcut.
  if (input.ctrlKey && input.altKey) return null;
  if (input.metaKey && input.ctrlKey) return null;

  // Function keys without modifiers.
  if (!primary && !input.altKey) {
    if (key === "f6") {
      return { command: input.shiftKey ? "focusPrevious" : "focusNext", allowInEditable: true };
    }
    if (key === "f5") {
      return { command: "reload", allowInEditable: false };
    }
  }

  // Control+Tab cycles browser tabs on every platform (macOS uses Control,
  // not Command, so it does not collide with the app's Cmd+Tab).
  if (input.ctrlKey && !input.metaKey && !input.altKey && key === "tab") {
    return { command: input.shiftKey ? "previousTab" : "nextTab", allowInEditable: true };
  }

  // Alt+Arrow (Windows/Linux) navigates history; Option+Arrow is word movement
  // inside editable fields and stays with the input there.
  if (input.altKey && !primary && !input.ctrlKey && !input.metaKey) {
    if (key === "arrowleft") return { command: "back", allowInEditable: false };
    if (key === "arrowright") return { command: "forward", allowInEditable: false };
  }

  if (primary && !input.altKey) {
    if (key === "l") return { command: "location", allowInEditable: true };
    if (key === "t") {
      return { command: input.shiftKey ? "reopen" : "newTab", allowInEditable: true };
    }
    if (key === "w") return { command: "closeTab", allowInEditable: true };
    if (key === "r") return { command: "reload", allowInEditable: false };
    if (key === "f") return { command: "find", allowInEditable: true };
    if (key === "d") return { command: "bookmark", allowInEditable: true };
    if (key === "j") return { command: "downloads", allowInEditable: true };
    if (key === "s") return { command: "localSave", allowInEditable: true };
    if (key === "[" && platform === "macos") return { command: "back", allowInEditable: false };
    if (key === "]" && platform === "macos") return { command: "forward", allowInEditable: false };
    if (key === "+" || key === "=" || code === "NumpadAdd") {
      return { command: "zoomIn", allowInEditable: true };
    }
    if (key === "-" || key === "_" || code === "NumpadSubtract") {
      return { command: "zoomOut", allowInEditable: true };
    }
    if (key === "0" || code === "Numpad0") {
      return { command: "zoomReset", allowInEditable: true };
    }
    if (!input.shiftKey && /^[1-9]$/.test(key)) {
      return { command: `selectTab:${key}`, allowInEditable: true };
    }
  }
  return null;
}

const recentDispatches = new Map<string, { at: number; source: string }>();
const CROSS_SOURCE_DEBOUNCE_MS = 80;

/** Dispatch a command with cross-source dedupe (native adapter vs DOM key). */
export async function dispatchBrowserCommand(
  command: string,
  options: BrowserCommandOptions = {},
  now: () => number = Date.now,
): Promise<boolean> {
  const normalized = normalizeBrowserCommand(command);
  const source = options.source ?? "dom";
  const previous = recentDispatches.get(normalized);
  if (previous && previous.source !== source && now() - previous.at < CROSS_SOURCE_DEBOUNCE_MS) {
    return true;
  }
  recentDispatches.set(normalized, { at: now(), source });
  if (recentDispatches.size > 64) {
    const oldest = recentDispatches.keys().next().value;
    if (oldest !== undefined) recentDispatches.delete(oldest);
  }
  return executeBrowserCommand(command, { ...options, source });
}

/** Test hook: forget debounce history between cases. */
export function resetBrowserShortcutStateForTests(): void {
  recentDispatches.clear();
}

export function resolveDomShortcutEvent(event: KeyboardEvent, target: EventTarget | null): BrowserShortcutMatch | null {
  const match = resolveBrowserShortcut({
    key: event.key,
    code: event.code,
    ctrlKey: event.ctrlKey,
    metaKey: event.metaKey,
    altKey: event.altKey,
    shiftKey: event.shiftKey,
    isComposing: event.isComposing,
    keyCode: event.keyCode,
    location: event.location,
    repeat: event.repeat,
    editable: isEditableTarget(target),
    layerOpen: isLayerOpen(target, (target as Node | null)?.ownerDocument ?? document),
  });
  if (!match) return null;
  if ((target instanceof Element && target.closest(EDITABLE_SELECTOR)) && !match.allowInEditable) return null;
  return match;
}

/**
 * Install browser shortcuts for the current window. Returns a cleanup that
 * removes the DOM listener and native command subscription.
 */
export function installBrowserShortcuts(win: Window = window): () => void {
  const keydown = (event: KeyboardEvent) => {
    if (event.defaultPrevented) return;
    if (event.key === "Escape") return; // layered Escape is handled by the surface
    const match = resolveDomShortcutEvent(event, event.target);
    if (!match) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    void dispatchBrowserCommand(match.command, { source: "dom" }).catch(() => undefined);
  };
  win.addEventListener("keydown", keydown, { capture: true });
  const uninstallNative = installBrowserNativeCommandListener();
  return () => {
    win.removeEventListener("keydown", keydown, { capture: true });
    uninstallNative();
  };
}

/** Subscribe to `browser://command` (page-focused native key adapter). */
export function installBrowserNativeCommandListener(): () => void {
  let disposed = false;
  let unlisten: UnlistenFn | null = null;
  void listenBrowserCommands((event) => {
    if (disposed) return;
    void dispatchBrowserCommand(event.command, { source: "native", tabId: event.tabId }).catch(() => undefined);
  }).then((stop) => {
    if (disposed) stop();
    else unlisten = stop;
  }).catch(() => undefined);
  return () => {
    disposed = true;
    unlisten?.();
    unlisten = null;
  };
}

export { EDITABLE_SELECTOR, LAYER_SELECTOR };
