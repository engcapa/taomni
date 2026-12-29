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

function unlocked(owner: LocalHtmlOwner) {
  const vault = useVaultStore.getState();
  return !owner.getSnapshot().covered && vault.state !== "locked" &&
    !vault.requiresUnlock && !vault.transitionPending;
}

function available(owner: LocalHtmlOwner) {
  return unlocked(owner) && !useOfflineExit.getState().held && !useHtmlClosePromptStore.getState().active;
}

export function trackHtmlReturns(owner: LocalHtmlOwner): () => void {
  const win = getCurrentWindow();
  if (win.label !== "main") return () => undefined;
  // Core consumes a notice only once. Coalesce duplicate wakeups before
  // they enqueue another native claim, without retaining an unbounded log.
  const recent = new Set<string>();
  let disposed = false;
  let unsubscribe: (() => void) | undefined;

  async function accept(notice: unknown) {
    if (disposed || typeof notice !== "string" || !/^[a-f0-9]{32}$/.test(notice) || !unlocked(owner)) return;
    if (recent.has(notice)) return;
    recent.add(notice);
    if (recent.size > 64) recent.delete(recent.values().next().value!);
    const origin = useAppStore.getState().activeSideTab;
    const ready = available(owner);
    const docs = await owner.acceptReturn(notice, () => ready && !disposed && available(owner));
    if (disposed || !available(owner)) return;
    const { activeId, pending } = owner.getSnapshot();
    const selected = docs.find(doc => doc.id === activeId);
    if (!selected || !docs.every(doc => pending?.some(item =>
      item.id === doc.id && item.generation === doc.generation))) return;
    for (const doc of docs) loadLocalHtmlUiState(doc.id);
    const app = useAppStore.getState();
    if (app.activeSideTab !== origin) return;
    if (app.activeSideTab !== "html-preview") app.setActiveSideTab("html-preview");
    requestAnimationFrame(() => {
      const current = owner.getSnapshot();
      if (!disposed && available(owner) && current.activeId === activeId &&
        current.pending?.some(item => item.id === activeId && item.generation === selected.generation) &&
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
    if (disposed) return;
    disposed = true;
    unsubscribe?.();
  };
}
