/**
 * Terminal web links: xterm's WebLinksAddon stays the click source (so the
 * Ctrl/Cmd+click activation, selection and file-link provider keep their
 * existing semantics), while the resolved URL is frozen into the shared web
 * link menu for right-click / Shift+F10 actions.
 */
import type { Terminal } from "@xterm/xterm";
import { WebLinksAddon } from "@xterm/addon-web-links";
import {
  buildWebLinkMenuItems,
  getDefaultLinkTarget,
  isWebLinkHref,
  openWebLink,
  primeWebLinkTarget,
} from "../../../lib/webLinks/openWebLink";
import type { TranslateFn } from "../../../lib/i18n";
import type { MenuItem } from "../../ContextMenu";

const hovered = new WeakMap<Terminal, string>();
const URL_TOKEN = /https?:\/\/[^\s"'<>`]+/i;

/** Extract a validated HTTP(S) web link from terminal selection text. */
export function terminalWebLinkHrefFromText(text: string): string | null {
  const trimmed = text.trim();
  if (!trimmed) return null;
  if (isWebLinkHref(trimmed)) return trimmed;
  const match = URL_TOKEN.exec(trimmed);
  return match && isWebLinkHref(match[0]) ? match[0] : null;
}

/**
 * Resolve the link the terminal context menu should act on: a web URL in the
 * selection wins; otherwise the URL currently hovered by WebLinksAddon. File
 * paths (including `file://`) never resolve here and stay with `fileLinks`.
 */
export function resolveTerminalWebLink(
  term: Terminal | null,
  selection: string,
): { href: string; from: "selection" | "hover" } | null {
  if (selection.trim()) {
    const href = terminalWebLinkHrefFromText(selection);
    return href ? { href, from: "selection" } : null;
  }
  const hoveredHref = term ? hovered.get(term) : undefined;
  if (hoveredHref && isWebLinkHref(hoveredHref)) return { href: hoveredHref, from: "hover" };
  return null;
}

/**
 * Install the xterm web-link provider. Click activation keeps xterm's own
 * gesture handling; only a left-button activation opens a link, so a right
 * click can open the context menu without also dispatching the link.
 */
export function installTerminalWebLinks(
  term: Terminal,
  options: { onOpenError: (message: string) => void },
): { dispose: () => void } {
  const addon = new WebLinksAddon(
    (event, uri) => {
      if (event && typeof event.button === "number" && event.button !== 0) return;
      if (!isWebLinkHref(uri)) return;
      void openWebLink({ href: uri, source: "terminal" }).then((result) => {
        if (!result.ok) options.onOpenError(result.error);
      });
    },
    {
      hover: (_event, text) => { hovered.set(term, text); },
      leave: () => { hovered.delete(term); },
    },
  );
  term.loadAddon(addon);
  return {
    dispose: () => {
      hovered.delete(term);
      const disposable = addon as { dispose?: () => void };
      if (typeof disposable.dispose === "function") disposable.dispose();
    },
  };
}

/**
 * Shared link rows for the terminal context menu. The href and source are
 * frozen when the menu opens; invalidating the terminal source (tab closed or
 * unmounted) makes the rows a no-op instead of falling back to the selection.
 */
export function terminalWebLinkMenu(
  term: Terminal | null,
  selection: string,
  report: (message: string) => void,
  translate?: TranslateFn,
): MenuItem[] {
  const resolved = resolveTerminalWebLink(term, selection);
  if (!resolved || !term) return [];
  primeWebLinkTarget();
  const frozenHref = resolved.href;
  const isValid = () => {
    const element = term.element;
    return !element || element.isConnected;
  };
  return buildWebLinkMenuItems({
    href: frozenHref,
    source: "terminal",
    defaultTarget: getDefaultLinkTarget(),
    translate,
    isValid,
    onError: (failure) => {
      if (failure.code !== "source-changed") report(failure.error);
    },
  });
}
