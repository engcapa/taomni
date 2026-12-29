/** A detached WebView can request a return by sending its version list to
 * Core. Only an authenticated main-window claim may publish the pending
 * references. The event itself must never carry file data or authority. */
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useAppStore } from "../../stores/appStore";
import { useVaultStore } from "../../stores/vaultStore";
import { useHtmlClosePromptStore } from "./localHtmlClosePrompt";
import { useOfflineExit } from "./localHtmlExit";
import type { LocalHtmlOwner } from "./localHtmlOwner";
import { loadLocalHtmlUiState } from "./localHtmlTransferState";

function available(owner: LocalHtmlOwner) {
  const vault = useVaultStore.getState();
  return !owner.getSnapshot().covered && vault.state !== "locked" &&
    !vault.requiresUnlock && !vault.transitionPending && !useOfflineExit.getState().held &&
    !useHtmlClosePromptStore.getState().active;
}

export function trackHtmlReturns(owner: LocalHtmlOwner): () => void {
  const win = getCurrentWindow();
  if (win.label !== "main") return () => undefined;
  let disposed = false;
  let unsubscribe: (() => void) | undefined;

  async function accept(notice: unknown) {
    if (disposed || typeof notice !== "string" || !/^[a-f0-9]{32}$/.test(notice) || !available(owner)) return;
    const docs = await owner.acceptReturn(notice);
    if (disposed || !available(owner)) return;
    const { activeId, pending } = owner.getSnapshot();
    if (!docs.some(doc => doc.id === activeId) || !pending?.some(doc => doc.id === activeId)) return;
    for (const doc of docs) loadLocalHtmlUiState(doc.id);
    const app = useAppStore.getState();
    if (app.activeSideTab !== "html-preview") app.setActiveSideTab("html-preview");
    requestAnimationFrame(() => {
      if (!disposed && available(owner) && owner.getSnapshot().activeId === activeId &&
        useAppStore.getState().activeSideTab === "html-preview" && document.activeElement === document.body) {
        document.getElementById(`html-tab-${activeId}`)?.focus();
      }
    });
  }

  void win.listen<unknown>("viewer-local-html-return", event => {
    void accept(event.payload).catch(() => {
      // A replaced or expired window cannot approve the original return.
      // The sending window owns the visible error and its retry action.
    });
  }).then(stop => {
    if (disposed) stop();
    else unsubscribe = stop;
  }).catch(() => undefined);

  return () => {
    disposed = true;
    unsubscribe?.();
  };
}
