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
  // Comparing just the final side tab cannot see a round trip or a new
  // editor selection within that tab. Ownership and activation are separate.
  let selection = 0;
  const changed = () => { selection += 1; };
  const stopTracking = useAppStore.subscribe((app, previous) => {
    if (app.activeSideTab !== previous.activeSideTab || app.activeTabId !== previous.activeTabId) changed();
  });
  document.addEventListener("focusin", changed, true);
  let focusFrame: number | undefined;
  let unsubscribe: (() => void) | undefined;

  async function accept(notice: unknown) {
    if (disposed || typeof notice !== "string" || !/^[a-f0-9]{32}$/.test(notice) || !unlocked(owner)) return;
    if (recent.has(notice)) return;
    recent.add(notice);
    if (recent.size > 64) recent.delete(recent.values().next().value!);
    const origin = useAppStore.getState().activeSideTab;
    const startedAt = selection;
    const ready = available(owner);
    const docs = await owner.acceptReturn(notice, () => ready && !disposed && available(owner));
    if (disposed || !available(owner)) return;
    const { activeId, pending } = owner.getSnapshot();
    const selected = docs.find(doc => doc.id === activeId);
    if (!selected || !docs.every(doc => pending?.some(item =>
      item.id === doc.id && item.generation === doc.generation))) return;
    for (const doc of docs) loadLocalHtmlUiState(doc.id);
    const app = useAppStore.getState();
    if (selection !== startedAt || app.activeSideTab !== origin) return;
    if (app.activeSideTab !== "html-preview") app.setActiveSideTab("html-preview");
    const activatedAt = selection;
    if (focusFrame !== undefined) cancelAnimationFrame(focusFrame);
    focusFrame = requestAnimationFrame(() => {
      focusFrame = undefined;
      if (disposed || selection !== activatedAt || !available(owner)) return;
      const current = owner.getSnapshot();
      if (current.activeId === activeId &&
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
    stopTracking();
    document.removeEventListener("focusin", changed, true);
    if (focusFrame !== undefined) cancelAnimationFrame(focusFrame);
    unsubscribe?.();
  };
}
