import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { isTauriRuntime } from "../../lib/runtime";
import { registerLinkWindow } from "../../lib/webLinks/window";
import { createPortal } from "react-dom";
import { LiveWindowContext, type BeforeWindowMove } from "./liveWindowContext";
import { ExternalLink, PanelsTopLeft } from "lucide-react";
import { IconButton } from "../ui/IconButton";
import { useViewerLabels } from "../viewer/viewerLabels";

const activeInstanceCleanups = new Set<() => void>();
let hostUnloadListenersAttached = false;

function cleanupAllActiveLiveWindows(): void {
  const cleanups = Array.from(activeInstanceCleanups);
  activeInstanceCleanups.clear();
  for (const cleanup of cleanups) {
    try {
      cleanup();
    } catch {
      // Best-effort unload cleanup must remain isolated per child.
    }
  }
}

function ensureHostUnloadListeners(): void {
  if (hostUnloadListenersAttached || typeof window === "undefined") return;
  hostUnloadListenersAttached = true;
  window.addEventListener("pagehide", cleanupAllActiveLiveWindows);
  window.addEventListener("unload", cleanupAllActiveLiveWindows);
}

function syncElementAttributes(source: Element, dest: Element, preserveAttrs: ReadonlySet<string>): void {
  const sourceNames = new Set<string>();
  for (const attr of Array.from(source.attributes)) {
    sourceNames.add(attr.name);
    if (dest.getAttribute(attr.name) !== attr.value) {
      dest.setAttribute(attr.name, attr.value);
    }
  }
  for (const attr of Array.from(dest.attributes)) {
    if (!preserveAttrs.has(attr.name) && !sourceNames.has(attr.name)) {
      dest.removeAttribute(attr.name);
    }
  }
}

function createIncrementalStyleSync(dest: Document): { sync: () => void; dispose: () => void } {
  const styleNodes = new Map<Node, HTMLStyleElement>();
  const linkNodes = new Map<string, HTMLLinkElement>();
  const pendingRemovals = new Set<HTMLLinkElement>();
  let disposed = false;

  const sync = () => {
    if (disposed) return;
    const liveInline = new Set<Node>();
    const liveLinkHrefs = new Set<string>();
    const newLinks: HTMLLinkElement[] = [];

    for (const node of Array.from(document.head.querySelectorAll('style,link[rel="stylesheet"]'))) {
      if (node.tagName === "STYLE") {
        liveInline.add(node);
        const text = node.textContent ?? "";
        const existing = styleNodes.get(node);
        if (existing) {
          if (existing.textContent !== text) existing.textContent = text;
        } else {
          const clone = dest.createElement("style");
          clone.textContent = text;
          dest.head.appendChild(clone);
          styleNodes.set(node, clone);
        }
      } else if (node.tagName === "LINK") {
        const href = (node as HTMLLinkElement).href || node.getAttribute("href") || "";
        if (!href) continue;
        liveLinkHrefs.add(href);
        if (!linkNodes.has(href)) {
          const clone = dest.createElement("link");
          clone.rel = "stylesheet";
          clone.href = href;
          const media = node.getAttribute("media");
          if (media) clone.media = media;
          dest.head.appendChild(clone);
          linkNodes.set(href, clone);
          newLinks.push(clone);
        }
      }
    }

    for (const [sourceNode, clonedStyle] of Array.from(styleNodes.entries())) {
      if (!liveInline.has(sourceNode)) {
        clonedStyle.remove();
        styleNodes.delete(sourceNode);
      }
    }

    const obsoleteLinks: HTMLLinkElement[] = [];
    for (const [href, clonedLink] of Array.from(linkNodes.entries())) {
      if (!liveLinkHrefs.has(href)) {
        linkNodes.delete(href);
        obsoleteLinks.push(clonedLink);
      }
    }

    if (obsoleteLinks.length > 0) {
      if (newLinks.length === 0) {
        for (const oldLink of obsoleteLinks) oldLink.remove();
      } else {
        // Keep obsolete stylesheets attached until replacement stylesheets settle.
        for (const oldLink of obsoleteLinks) pendingRemovals.add(oldLink);
        let remaining = newLinks.length;
        const finishOne = () => {
          remaining -= 1;
          if (remaining > 0) return;
          for (const oldLink of obsoleteLinks) {
            pendingRemovals.delete(oldLink);
            oldLink.remove();
          }
        };
        for (const added of newLinks) {
          added.addEventListener("load", finishOne, { once: true });
          added.addEventListener("error", finishOne, { once: true });
        }
      }
    }
  };

  return {
    sync,
    dispose: () => {
      disposed = true;
      styleNodes.clear();
      linkNodes.clear();
      pendingRemovals.clear();
    },
  };
}

const PRESERVED_BODY_ATTRS = new Set(["data-live-window"]);
const NO_PRESERVED_ATTRS = new Set<string>();

// The portal target never changes. Moving its host preserves the React tree,
// editor history, event handlers, backend sessions and in-memory credentials.
function mountWindow(child: Window, host: HTMLElement, title: string, onChildClosed: () => void) {
  const dest = child.document;
  const base = dest.createElement("base");
  base.href = document.baseURI;
  dest.head.appendChild(base);
  dest.title = "Taomni · " + title;
  dest.body.dataset.liveWindow = "true";

  const syncTheme = () => {
    syncElementAttributes(document.documentElement, dest.documentElement, NO_PRESERVED_ATTRS);
    syncElementAttributes(document.body, dest.body, PRESERVED_BODY_ATTRS);
  };
  const styleSync = createIncrementalStyleSync(dest);

  let themeObserver: MutationObserver | null = null;
  let headObserver: MutationObserver | null = null;
  let pollTimer: number | null = null;
  let releaseLinkWindow: (() => void) | undefined;
  let stopped = false;

  const stop = () => {
    if (stopped) return;
    stopped = true;
    releaseLinkWindow?.();
    themeObserver?.disconnect();
    themeObserver = null;
    headObserver?.disconnect();
    headObserver = null;
    styleSync.dispose();
    if (pollTimer !== null) {
      window.clearInterval(pollTimer);
      pollTimer = null;
    }
    try {
      child.removeEventListener("pagehide", onChildClosed);
    } catch {
      // Child window may already be torn down.
    }
  };

  try {
    syncTheme();
    styleSync.sync();
    themeObserver = new MutationObserver(syncTheme);
    themeObserver.observe(document.documentElement, { attributes: true });
    themeObserver.observe(document.body, { attributes: true });
    headObserver = new MutationObserver(styleSync.sync);
    headObserver.observe(document.head, { childList: true, subtree: true, attributes: true, characterData: true });
    dest.body.appendChild(host);
    releaseLinkWindow = registerLinkWindow(child, host);
    child.addEventListener("pagehide", onChildClosed, { once: true });
    pollTimer = window.setInterval(() => {
      if (child.closed) onChildClosed();
    }, 400);
  } catch (error) {
    stop();
    throw error;
  }

  return stop;
}

export function LiveWindow({ title, children, detachHost, onChildClose }: {
  onChildClose?: () => void;
  detachHost?: HTMLElement | null;
  title: string; children: (detached: boolean) => ReactNode;
}) {
  const label = useViewerLabels();
  const home = useRef<HTMLDivElement>(null);
  const [host] = useState(() => {
    const node = document.createElement("div");
    node.className = "relative h-full min-h-0 w-full min-w-0";
    return node;
  });
  const [childBody, setChildBody] = useState<HTMLElement | null>(null);
  const detached = childBody !== null;
  const [guards] = useState(() => new Set<BeforeWindowMove>());
  const moving = useRef(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const returning = useRef<(() => void) | null>(null);
  const mountedRef = useRef(true);
  const closeRef = useRef(onChildClose);
  useLayoutEffect(() => { closeRef.current = onChildClose; }, [onChildClose]);

  useLayoutEffect(() => {
    mountedRef.current = true;
    ensureHostUnloadListeners();
    home.current!.appendChild(host);
    return () => {
      mountedRef.current = false;
      returning.current?.();
      host.remove();
    };
  }, [host]);

  const detach = () => {
    if (returning.current) return;
    let child: Window | null = null;
    let stopObservers: (() => void) | null = null;
    let cleaned = false;

    const closeChildWindow = (popup: Window | null) => {
      if (!popup) return;
      const closePopup = () => {
        try {
          if (!popup.closed) popup.close();
        } catch {
          // The native child can disappear before the WindowProxy is invalidated.
        }
      };
      if (isTauriRuntime()) {
        try {
          // Closing the WebView alone can leave its native frame behind.
          // Notify the owner of this specific child on every desktop platform.
          popup.document.title = "taomni-live-window-reattached";
          window.setTimeout(closePopup, 750);
          return;
        } catch {
          // A partially mounted popup may not have a writable document.
        }
      }
      closePopup();
    };

    const cleanup = (origin: "reattach" | "child-closed" | "host-unload" | "mount-error") => {
      if (cleaned) return;
      cleaned = true;
      if (returning.current === reattachFn) {
        returning.current = null;
      }
      activeInstanceCleanups.delete(unloadCleanup);
      try {
        stopObservers?.();
      } catch {
        // Ignore observer teardown errors.
      }
      stopObservers = null;
      if (home.current && host.parentElement !== home.current) {
        home.current.appendChild(host);
      }
      if (mountedRef.current) {
        setChildBody(null);
      }
      // Restore DOM ownership before invoking the original tab's dirty guard.
      // Cancelled prompts keep the same live draft accessible in the host.
      if (origin === "child-closed" && mountedRef.current) {
        closeRef.current?.();
      } else if (origin !== "child-closed") {
        closeChildWindow(child);
      }
      if (origin !== "host-unload") {
        window.dispatchEvent(new Event("resize"));
      }
    };

    const reattachFn = () => cleanup("reattach");
    const childClosedFn = () => cleanup("child-closed");
    const unloadCleanup = () => cleanup("host-unload");

    try {
      child = window.open("about:blank", "_blank", "popup,width=1150,height=780,resizable=yes");
      if (!child || child.closed) throw new Error(label("无法打开分离窗口", "Could not open window"));
      stopObservers = mountWindow(child, host, title, childClosedFn);
      returning.current = reattachFn;
      activeInstanceCleanups.add(unloadCleanup);
      setChildBody(child.document.body);
      setError("");
    } catch (reason) {
      cleanup("mount-error");
      if (mountedRef.current) {
        setError(reason instanceof Error ? reason.message : String(reason));
      }
    }
  };

  const move = async (back: boolean) => {
    if (moving.current) return;
    moving.current = true;
    setBusy(true);
    setError("");
    const previous = host.ownerDocument;
    try {
      // Adopting an iframe destroys its browsing context. Let its owning
      // renderer checkpoint the current edit before moving any DOM nodes.
      for (const guard of guards) await guard();
      if (!mountedRef.current || host.ownerDocument !== previous) return;
      if (back) returning.current?.();
      else detach();
    } catch (reason) {
      if (mountedRef.current) setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      moving.current = false;
      if (mountedRef.current) setBusy(false);
    }
  };

  const button = (back: boolean, source = false) => <IconButton type="button"
    disabled={busy} aria-busy={busy || undefined}
    className={`taomni-platform-toolbar-button live-window-action shrink-0 ${
      !back && detachHost ? "" : "live-window-floating-action absolute bottom-1 right-2 z-[var(--taomni-z-sticky)] bg-[var(--taomni-quick-bg)]"
    }`}
    data-testid={source ? "live-window-return-here" : back ? "live-window-reattach" : "live-window-detach"}
    label={back ? label("还原到主窗口", "Reattach to main window") : label("分离窗口", "Detach window")}
    onClick={() => void move(back)}>
    {back ? <PanelsTopLeft className="h-3.5 w-3.5" /> : <ExternalLink className="h-3.5 w-3.5" />}
  </IconButton>;
  return <div className="relative h-full min-h-0 w-full min-w-0 flex-1" data-testid="live-window" data-detached={detached}>
    <div className="h-full min-h-0" ref={home} />
    {detached && <div data-testid="live-window-away">{button(true, true)}</div>}
    {error && createPortal(<div role="alert" className="absolute inset-x-0 bottom-8 z-[var(--taomni-z-toast)] bg-[var(--taomni-panel-bg)] text-ui-danger">{error}</div>, childBody ?? host)}
    {createPortal(<LiveWindowContext.Provider value={{ child: childBody, guards }}>
      {children(detached)}
    </LiveWindowContext.Provider>, host)}
    {createPortal(button(detached), childBody ?? detachHost ?? host)}
  </div>;
}
