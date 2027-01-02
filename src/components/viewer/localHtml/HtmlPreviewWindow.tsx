import { useCallback, useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getAppPlatform, isTauriRuntime } from "../../../lib/runtime";
import { t as translate, useT } from "../../../lib/i18n";
import { alertAppDialog } from "../../../lib/appDialogs";
import { useDocumentStore } from "../../../stores/documentStore";
import { offlineHtml, receiveOfflineHtml } from "../../../lib/openFile/offlineHtml";
import { orderedHtmlReferences } from "../../../lib/openFile/localHtmlOwner";
import { closeHtmlSelection } from "../../../lib/openFile/localHtmlClose";
import { HtmlExitParticipant } from "../../../lib/openFile/localHtmlExit";
import { trackLocalHtmlAccess } from "../../../lib/openFile/localHtmlAccess";
import { trackMailPreviews } from "../../../lib/openFile/localHtmlMail";
import { HtmlVaultObserver } from "../../../lib/openFile/localHtmlVault";
import { loadLocalHtmlUiState } from "../../../lib/openFile/localHtmlTransferState";
import { startWindowDrag } from "../../../lib/windowDrag";
import { WindowControls } from "../../window/WindowControls";
import { WindowResizeHandles } from "../../window/WindowResizeHandles";
import { Button } from "../../ui/Button";
import { HtmlCloseDialog } from "./HtmlCloseDialog";
import { OfflineHtmlWorkspace } from "./OfflineHtmlWorkspace";

export function HtmlPreviewWindow({ id }: { id: string }) {
  const t = useT();
  const [ready, setReady] = useState(false);
  const [failed, setFailed] = useState(false);
  const [committing, setCommitting] = useState(false);
  const closing = useRef(false);
  const label = "html-preview-" + id;
  const valid = isTauriRuntime() && /^[0-9a-f]{32}$/.test(id) && getCurrentWindow().label === label;
  const close = useCallback(async () => {
    if (!valid || closing.current) return;
    closing.current = true;
    try {
      const state = offlineHtml.getSnapshot();
      if (state.covered) {
        // Never reveal a filename or choose a discard for the user. A
        // clean, redacted window can still close without prompting.
        const files = Object.values(useDocumentStore.getState().documents);
        if (files.some(file => file.dirty || file.loading || file.saving)) {
          await alertAppDialog({ title: translate("html.lockedTitle"), message: translate("html.lockedBody") });
        } else if (offlineHtml.getSnapshot() === state) {
          await getCurrentWindow().destroy();
        }
        return;
      }
      const ids = orderedHtmlReferences(state).map(doc => doc.id);
      if (ids.length && !await closeHtmlSelection(offlineHtml, state, ids, "close", setCommitting)) return;
      const after = offlineHtml.getSnapshot();
      if (after.covered || orderedHtmlReferences(after).length) return;
      await getCurrentWindow().destroy();
    } catch {
      setFailed(true);
    } finally {
      closing.current = false;
    }
  }, [valid]);

  useEffect(() => {
    if (!valid) return;
    const win = getCurrentWindow();
    const stops: (() => void)[] = [];
    let disposed = false;
    const start = async () => {
      // Install activation and close handlers before acknowledging the move.
      // A WebView event alone is never proof that this document was selected.
      const unlisten = await win.listen<string>("viewer-local-html-focus", event => {
        if (!disposed && !closing.current && typeof event.payload === "string") {
          void offlineHtml.acceptFocus(event.payload).catch(() => undefined);
        }
      });
      if (disposed) { unlisten(); return; }
      stops.push(unlisten);
      const stopClose = await win.onCloseRequested(event => {
        event.preventDefault();
        if (!disposed) void close();
      });
      if (disposed) { stopClose(); return; }
      stops.push(stopClose);
      const stopExit = await new HtmlExitParticipant(offlineHtml, true).listen();
      if (disposed) { stopExit(); return; }
      stops.push(stopExit);
      stops.push(trackMailPreviews(offlineHtml));
      stops.push(trackLocalHtmlAccess(offlineHtml));
      const vault = new HtmlVaultObserver(offlineHtml, true);
      stops.push(() => vault.dispose());
      await vault.listen();
      if (disposed) return;
      const refresh = () => { void vault.refresh(); };
      window.addEventListener("focus", refresh);
      stops.push(() => window.removeEventListener("focus", refresh));
      try {
        await receiveOfflineHtml(label);
      } catch (error) {
        await vault.refresh();
        if (!offlineHtml.getSnapshot().covered && !orderedHtmlReferences(offlineHtml.getSnapshot()).length) {
          throw error;
        }
      }
      if (disposed) return;
      for (const doc of orderedHtmlReferences(offlineHtml.getSnapshot())) loadLocalHtmlUiState(doc.id);
      setReady(true);
      await vault.refresh();
    };
    void start().catch(() => { if (!disposed) setFailed(true); });
    return () => {
      disposed = true;
      for (const stop of stops) stop();
    };
  }, [valid, label, close]);

  return (
    <main className="html-doc-window" data-testid="html-preview-window" data-window-id={id}
      data-platform={getAppPlatform()} aria-busy={committing}>
      <header className="html-doc-titlebar" data-window-drag onMouseDown={startWindowDrag}>
        <span className="min-w-0 flex-1 truncate">{t("html.workspaceTitle")}</span>
        {getAppPlatform() !== "macos" && <WindowControls onClose={() => void close()} />}
      </header>
      {(!valid || failed) && <div className="html-doc-error" role="alert">
        {t("html.sessionChanged")}
        {valid && <Button onClick={() => void close()}>{t("html.close")}</Button>}
      </div>}
      {valid && !ready && !failed && <div role="status" className="html-doc-status">{t("html.loading")}</div>}
      {ready && <OfflineHtmlWorkspace detached onEmpty={() => void close()} />}
      <HtmlCloseDialog />
      <WindowResizeHandles />
    </main>
  );
}
