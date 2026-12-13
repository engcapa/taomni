import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { isTauriRuntime, getAppPlatform } from "../../lib/runtime";
import { createPortal } from "react-dom";
import { AppWindow, PanelsTopLeft } from "lucide-react";
import { IconButton } from "../ui/IconButton";
import { useViewerLabels } from "../viewer/viewerLabels";

// The portal target never changes. Moving its host preserves the React tree,
// editor history, event handlers, backend sessions and in-memory credentials.
function mountWindow(child: Window, host: HTMLElement, title: string, restore: () => void) {
  const dest = child.document;
  const base = dest.createElement("base");
  base.href = document.baseURI;
  dest.head.appendChild(base);
  dest.title = "Taomni · " + title;
  dest.body.dataset.liveWindow = "true";
  const theme = () => {
    for (const target of [document.documentElement, document.body]) {
      const copy = target === document.body ? dest.body : dest.documentElement;
      for (const attr of Array.from(target.attributes)) copy.setAttribute(attr.name, attr.value);
    }
  };
  const styles = () => {
    dest.head.querySelectorAll("style,link").forEach((node) => node.remove());
    for (const node of document.head.querySelectorAll('style,link[rel="stylesheet"]')) {
      dest.head.appendChild(node.cloneNode(true));
    }
  };
  theme();
  styles();
  const observer = new MutationObserver(theme);
  observer.observe(document.documentElement, { attributes: true });
  observer.observe(document.body, { attributes: true });
  const sheets = new MutationObserver(styles);
  sheets.observe(document.head, { childList: true, subtree: true });
  dest.body.appendChild(host);
  child.addEventListener("pagehide", restore, { once: true });
  const timer = window.setInterval(() => { if (child.closed) restore(); }, 400);
  return () => {
    observer.disconnect();
    sheets.disconnect();
    window.clearInterval(timer);
    child.removeEventListener("pagehide", restore);
  };
}

export function LiveWindow({ title, children }: {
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
  const [error, setError] = useState("");
  const returning = useRef<(() => void) | null>(null);
  useLayoutEffect(() => {
    home.current!.appendChild(host);
    return () => {
      returning.current?.();
      host.remove();
    };
  }, [host]);
  const detach = () => {
    if (returning.current) return;
    let child: Window | null = null;
    try {
      child = window.open("about:blank", "_blank", "popup,width=1150,height=780,resizable=yes");
      if (!child || child.closed) throw new Error(label("无法打开分离窗口", "Could not open window"));
      const popup = child;
      const restore = () => {
        if (returning.current !== restore) return;
        returning.current = null;
        stop();
        home.current?.appendChild(host);
        setChildBody(null);
        if (!popup.closed) {
          // WebKit leaves an empty native shell after window.close(). Release
          // that specific child after the portal has returned to its owner.
          if (isTauriRuntime() && getAppPlatform() !== "windows") {
            popup.document.title = "taomni-live-window-reattached";
          } else popup.close();
        }
        window.dispatchEvent(new Event("resize"));
      };
      const stop = mountWindow(popup, host, title, restore);
      returning.current = restore;
      setChildBody(popup.document.body);
      setError("");
    } catch (reason) {
      home.current?.appendChild(host);
      child?.close();
      setError(String(reason));
    }
  };
  const button = (back: boolean, source = false) => <IconButton type="button"
    className="absolute bottom-1 right-2 z-[var(--taomni-z-sticky)] bg-[var(--taomni-quick-bg)]"
    data-testid={source ? "live-window-return-here" : back ? "live-window-reattach" : "live-window-detach"}
    label={back ? label("还原到主窗口", "Reattach to main window") : label("分离窗口", "Detach window")}
    onClick={back ? () => returning.current?.() : detach}>
    {back ? <PanelsTopLeft /> : <AppWindow />}
  </IconButton>;
  return <div className="relative h-full min-h-0 w-full min-w-0 flex-1" data-testid="live-window" data-detached={detached}>
    <div className="h-full min-h-0" ref={home} />
    {detached && <div data-testid="live-window-away">{button(true, true)}</div>}
    {error && <div role="alert" className="absolute inset-x-0 bottom-8 text-ui-danger">{error}</div>}
    {createPortal(children(detached), host)}
    {createPortal(button(detached), childBody ?? host)}
  </div>;
}
