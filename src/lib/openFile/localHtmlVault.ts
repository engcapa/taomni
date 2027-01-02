/** The Vault store is window-local. Core hides detached shells and sends a
 * wakeup to each registered owner. A fresh status check is the only source
 * of native lock state. No event supplies a file, lease or permission. */
import { getCurrentWindow } from "@tauri-apps/api/window";
import { flushSync } from "react-dom";
import { useDocumentStore } from "../../stores/documentStore";
import { useVaultStore } from "../../stores/vaultStore";
import { localHtmlVaultIpc } from "../ipc/localHtmlVault";
import { isTauriRuntime } from "../runtime";
import { viewerReleaseTemp } from "../viewer";
import { abortHtmlPrompt, useHtmlClosePromptStore } from "./localHtmlClosePrompt";
import { trackLocalHtmlAccess } from "./localHtmlAccess";
import { trackMailPreviews } from "./localHtmlMail";
import { trackHtmlReturns } from "./localHtmlReturn";
import { orderedHtmlReferences, type LocalHtmlOwner } from "./localHtmlOwner";
import { resetLocalHtmlTabUiState } from "./localHtmlTransferState";
import { offlineHtml, retireOfflineReceiver } from "./offlineHtml";
import { documentPathKey } from "./pathIdentity";

function cover(owner: LocalHtmlOwner, force: boolean) {
  const docs = orderedHtmlReferences(owner.getSnapshot());
  const prompt = useHtmlClosePromptStore.getState();
  const affected = new Set(docs.map(doc => doc.id));
  if (prompt.active && prompt.entries.some(entry => entry.tabIds.some(id => affected.has(id)))) abortHtmlPrompt();
  owner.suspend(force);
  if (owner === offlineHtml) retireOfflineReceiver();
  for (const doc of docs) {
    resetLocalHtmlTabUiState(doc.id);
    if (doc.source !== "remote-temp" && doc.source !== "mail-attachment") continue;
    const store = useDocumentStore.getState();
    const file = store.documents[documentPathKey(doc.path)];
    if (!file) {
      if (!isTauriRuntime()) void viewerReleaseTemp(doc.path).catch(() => undefined);
    } else if (file.readOnlyReason && !file.dirty && !file.saving) {
      store.release(doc.path, isTauriRuntime() ? { temporaryOwner: "native" } : undefined);
    }
  }
}

export class HtmlVaultObserver {
  private epoch = -1;
  private request = 0;
  private disposed = false;
  private stop?: () => void;

  constructor(private readonly owner: LocalHtmlOwner, private readonly detached: boolean) {}

  /** A lock request must cover main before the IPC starts, including when
   * revocation later fails. Only a verified unlock may clear that state. */
  lockNow(): void {
    this.request++;
    cover(this.owner, this.detached);
  }

  async listen(): Promise<void> {
    const stop = await localHtmlVaultIpc.listen(() => { void this.refresh(); });
    if (this.disposed) stop();
    else this.stop = stop;
  }

  dispose(): void {
    this.disposed = true;
    this.request++;
    this.stop?.();
  }

  async refresh(): Promise<void> {
    if (this.disposed) return;
    const request = ++this.request;
    const current = () => !this.disposed && request === this.request;
    try {
      if (!isTauriRuntime()) {
        if (this.mayResume()) await this.owner.resume(current);
        return;
      }
      const status = await localHtmlVaultIpc.status();
      if (!current() || status.epoch < this.epoch) return;
      const changed = this.epoch < status.epoch;
      this.epoch = status.epoch;
      if (status.covered || (changed && (status.locked || status.pending))) {
        // A hidden WebView may not get an animation frame. Commit the
        // redacted tree before acknowledging it to the native window.
        flushSync(() => cover(this.owner, this.detached || status.pending));
      }
      if (status.covered) {
        if (!this.detached || !this.owner.getSnapshot().covered ||
          document.querySelector('[data-testid="html-preview"], [data-testid="html-frame"], [data-testid="html-source"], [data-testid="html-document-tab"], [data-testid="browser-close-dialog"]')) return;
        await localHtmlVaultIpc.confirmCover(status.epoch);
      }
      if (!current() || status.locked || !this.mayResume()) return;
      await this.owner.resume(current);
    } catch {
      // A stale notice, interrupted release or destroyed shell grants no
      // access. A later focus or verified Vault transition can retry.
    }
  }

  private mayResume(): boolean {
    if (this.detached) return true;
    const vault = useVaultStore.getState();
    return !vault.requiresUnlock && !vault.transitionPending && vault.state !== "locked";
  }
}

export function trackOfflineHtmlLock(): () => void {
  const native = isTauriRuntime();
  if (native && getCurrentWindow().label !== "main") return () => undefined;
  const observer = new HtmlVaultObserver(offlineHtml, false);
  const stopAccess = trackLocalHtmlAccess(offlineHtml);
  const stopMail = native ? trackMailPreviews(offlineHtml) : undefined;
  const stopReturns = native ? trackHtmlReturns(offlineHtml) : undefined;
  const refresh = () => { void observer.refresh(); };
  const unsubscribe = useVaultStore.subscribe((current, previous) => {
    if (current.state === "locked" &&
      (previous.state !== "locked" || previous.securityEpoch !== current.securityEpoch)) {
      observer.lockNow();
    } else if (!current.transitionPending && current.state !== "locked" &&
      (previous.transitionPending || previous.state === "locked")) refresh();
  });
  if (useVaultStore.getState().state === "locked") observer.lockNow();
  if (native) {
    void observer.listen().then(refresh, refresh);
    window.addEventListener("focus", refresh);
  }
  return () => {
    unsubscribe();
    stopAccess();
    stopMail?.();
    stopReturns?.();
    observer.dispose();
    window.removeEventListener("focus", refresh);
  };
}

/** Ask for a fresh unlock before collecting any application approvals.
 * A detached editor can hold the only draft. Main learns just whether a
 * review is needed, and never receives a child's paths or decisions. */
export async function unlockForDocumentReview(): Promise<boolean> {
  const vault = useVaultStore.getState();
  let required = Boolean(offlineHtml.getSnapshot().covered);
  if (!required && isTauriRuntime() && (vault.state === "locked" || vault.requiresUnlock)) {
    try { required = (await localHtmlVaultIpc.status()).reviewRequired; }
    catch { return false; }
  }
  if (!required) return true;
  if (vault.transitionPending) return false;
  try {
    const [{ ensureVaultReady }, { t }] = await Promise.all([import("../vaultGate"), import("../i18n")]);
    if (!await ensureVaultReady(t("html.unlockForReview"))) return false;
    const after = useVaultStore.getState();
    if (after.state !== "unlocked" || after.requiresUnlock || after.transitionPending) return false;
    await offlineHtml.resume();
    return !offlineHtml.getSnapshot().covered;
  } catch {
    return false;
  }
}
