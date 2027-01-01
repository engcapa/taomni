import { lazy, Suspense, useCallback, useEffect, useRef, useState } from "react";
import type { DraftChild } from "../../../src-tauri/crates/taomni-plugin-api/frontend/browserDrafts";
import { isDraftWindow, joinBrowserDrafts, type DraftPeer } from "../../lib/browserDrafts";
import { Button } from "../ui/Button";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { broadcastReattach, clearDetachedHandoff, consumeDetachedHandoff } from "../../lib/detachedSession";
import { closeCurrentDetachedWindow } from "../../lib/detachWindowing";
import { readWindowTab } from "../../lib/pluginTabs";
import { usePluginFrontendRegistry } from "../../lib/usePluginFrontendRegistry";
import { useT } from "../../lib/i18n";
import { isTauriRuntime } from "../../lib/runtime";
import { useAppStore } from "../../stores/appStore";
import { PluginTabPane } from "./PluginTabPane";

const DetachedTool = lazy(() => import("./DetachedTool"));

export function PluginDetachedWindow({ id }: { id: string }) {
  const t = useT();
  const [error, setError] = useState<string | null>(null);
  const [returned, setReturned] = useState(false);
  const [tab] = useState(() => {
    const key = `taomni.plugin-window.${id}`;
    try {
      const saved = readWindowTab(consumeDetachedHandoff("plugin", id))
        ?? readWindowTab(JSON.parse(sessionStorage.getItem(key) ?? "null"));
      if (saved?.id !== id) return null;
      sessionStorage.setItem(key, JSON.stringify(saved));
      return saved;
    } catch { return null; }
  });
  usePluginFrontendRegistry(tab?.plugin?.slug ?? "");
  const moving = isDraftWindow(id) && tab?.plugin?.slug === "tao-browser" && tab.plugin.kind === "tao-browser";
  const label = useRef(t);
  label.current = t;
  const peer = useRef<DraftPeer | undefined>(undefined);
  const [drafts, setDrafts] = useState<DraftChild>();
  const [transferring, setTransferring] = useState(false);
  const [unavailable, setUnavailable] = useState(false);
  useEffect(() => {
    if (!moving) return;
    const channel = joinBrowserDrafts(id, setDrafts, () => setUnavailable(true));
    peer.current = channel;
    let disposed = false;
    const lock = () => {
      if (disposed) return;
      channel.dispose();
      setDrafts(undefined);
      setUnavailable(true);
    };
    const listener = isTauriRuntime() ? import("@tauri-apps/api/event")
      .then(({ listen }) => listen("browser-owner-revoked", lock)).catch(lock) : undefined;
    return () => {
      disposed = true;
      peer.current = undefined;
      channel.dispose();
      void listener?.then((stop) => { if (stop) stop(); });
    };
  }, [id, moving]);
  const reattaching = useRef(false);
  const closing = useRef(false);
  useEffect(() => {
    if (!tab) return;
    useAppStore.setState({ tabs: [tab], activeTabId: tab.id });
  }, [tab]);
  const publish = useCallback(() => {
    if (!tab || reattaching.current) return;
    reattaching.current = true;
    setReturned(true);
    broadcastReattach("plugin", id, tab);
    clearDetachedHandoff("plugin", id);
    try { sessionStorage.removeItem(`taomni.plugin-window.${id}`); } catch { /* noop */ }
  }, [id, tab]);
  const closeWindow = useCallback(async (reattach = false) => {
    if (closing.current || (reattach && !tab)) return;
    closing.current = true;
    setError(null);
    try {
      if (moving && !returned) {
        setTransferring(true);
        const restored = await peer.current?.returnToOwner();
        if (reattach && !restored) {
          setError(label.current("plugins.draftRejected"));
          return;
        }
        if (restored) setReturned(true);
        else peer.current?.dispose();
        clearDetachedHandoff("plugin", id);
        try { sessionStorage.removeItem(`taomni.plugin-window.${id}`); } catch { /* locator only */ }
      } else if (reattach && !moving) publish();
      else clearDetachedHandoff("plugin", id);
      if (isTauriRuntime()) await closeCurrentDetachedWindow();
      else window.close();
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setTransferring(false);
      closing.current = false;
    }
  }, [id, publish, tab, moving, returned]);
  useEffect(() => {
    if (!isTauriRuntime()) {
      // pagehide also fires on reload. Preview returns through the explicit
      // button; only the native close-request event establishes OS-close.
      return;
    }
    let disposed = false;
    let stop: (() => void) | undefined;
    void getCurrentWindow().onCloseRequested((event) => {
      event.preventDefault();
      if (!disposed) void closeWindow();
    }).then((unlisten) => {
      if (disposed) unlisten(); else stop = unlisten;
    }).catch((reason) => { if (!disposed) setError(String(reason)); });
    return () => { disposed = true; stop?.(); };
  }, [closeWindow]);
  return <div data-testid="plugin-detached-window" className="flex h-screen min-h-0 flex-col">
    <header className="flex shrink-0 items-center gap-3 border-b border-[var(--taomni-divider)] p-2 text-ui-body">
      <span className="min-w-0 flex-1 truncate">{tab?.title}</span>
      <Button data-testid="plugin-tab-reattach" disabled={!tab || (moving && (!drafts || unavailable))}
        busy={transferring} onClick={() => void closeWindow(true)}>
        {t(returned ? "plugins.closeWindow" : "plugins.reattach")}
      </Button>
    </header>
    {unavailable && <p role="alert" className="p-2 text-ui-body text-ui-danger">{t("plugins.draftUnavailable")}</p>}
    {error && <p role="alert" className="p-2 text-ui-body text-ui-danger">{error}</p>}
    <div className="min-h-0 flex-1">{returned
      ? <p data-testid="plugin-tab-returned" role="status" className="p-4 text-ui-body">{t("plugins.returned")}</p>
      : tab && tab.type !== "plugin" ? <Suspense fallback={null}>
        <DetachedTool tab={tab} onClose={() => void closeWindow()} />
      </Suspense>
      : moving && !drafts ? unavailable ? null : <p role="status" className="p-4 text-ui-body">{t("plugins.draftBusy")}</p>
      : tab ? <PluginTabPane tab={tab} active componentProps={drafts ? { draftWindow: drafts } : undefined} /> : <p role="alert">{t("plugins.detachedMissing")}</p>}</div>
  </div>;
}
