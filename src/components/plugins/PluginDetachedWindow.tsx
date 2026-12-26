import { lazy, Suspense, useCallback, useEffect, useRef, useState } from "react";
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
    if (reattach) publish();
    else clearDetachedHandoff("plugin", id);
    try {
      if (isTauriRuntime()) await closeCurrentDetachedWindow();
      else window.close();
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      closing.current = false;
    }
  }, [id, publish, tab]);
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
      <button type="button" data-testid="plugin-tab-reattach" className="taomni-btn px-2 py-1" disabled={!tab} onClick={() => void closeWindow(true)}>{t(returned ? "plugins.closeWindow" : "plugins.reattach")}</button>
    </header>
    {error && <p role="alert" className="p-2 text-ui-body text-ui-danger">{error}</p>}
    <div className="min-h-0 flex-1">{returned
      ? <p data-testid="plugin-tab-returned" role="status" className="p-4 text-ui-body">{t("plugins.returned")}</p>
      : tab && tab.type !== "plugin" ? <Suspense fallback={null}>
        <DetachedTool tab={tab} onClose={() => void closeWindow()} />
      </Suspense>
      : tab ? <PluginTabPane tab={tab} active /> : <p role="alert">{t("plugins.detachedMissing")}</p>}</div>
  </div>;
}
