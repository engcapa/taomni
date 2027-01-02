import { useEffect, useEffectEvent } from "react";
import { storage, type DatasetKind, type StorageStatus, type WakeHint } from "../../lib/storage";
import { MFA_COMMITTED, STORAGE_CONFIGURATION } from "../../lib/storageSignals";
import { subscribeNotesChanges } from "../../lib/notes/notesChanges";
import { observeLinkedDocuments } from "../../lib/storageLinkedDocuments";
import { useVaultStore } from "../../stores/vaultStore";

// The persistent shell owns business notifications. A Settings panel or
// editor opening/refreshing must never cause an extra background pass.
export function useStorageHost(status?: StorageStatus) {
  const enabled = !!(status?.spaces.length || status?.datasets?.length);
  const committed = useEffectEvent((kind: DatasetKind) => {
    if (status?.datasets?.some((d) => d.kind === kind && d.automatic)) {
      void storage.wake(kind).catch(() => {});
    }
  });
  const linked = useEffectEvent(() => {
    if (status?.spaces.some((s) => s.automatic)) {
      void storage.wake(undefined, { reason: "saved", scope: "files" }).catch(() => {});
    }
  });
  useEffect(() => {
    if (!enabled) return;
    const report = (reason: WakeHint["reason"]) => {
      void storage.wake(undefined, { reason, visibility: document.hidden ? "hidden" : "visible" }).catch(() => {});
    };
    const releaseFiles = observeLinkedDocuments(() => linked());
    const mfa = () => committed("totp");
    const online = () => report("online");
    const offline = () => report("offline");
    const resume = () => { if (!document.hidden) report("resume"); };
    const visible = () => report(document.hidden ? "window" : "resume");
    const config = () => report("config");
    const releaseVault = useVaultStore.subscribe((next, prior) => {
      if (next.state === "unlocked" && prior.state !== "unlocked") report("unlock");
    });
    const unsubscribe = subscribeNotesChanges(() => committed("notes"));
    window.addEventListener(MFA_COMMITTED, mfa);
    window.addEventListener(STORAGE_CONFIGURATION, config);
    window.addEventListener("online", online);
    window.addEventListener("offline", offline);
    window.addEventListener("focus", resume);
    window.addEventListener("pageshow", resume);
    document.addEventListener("visibilitychange", visible);
    report(navigator.onLine ? "startup" : "offline");
    return () => {
      releaseFiles();
      releaseVault();
      unsubscribe();
      window.removeEventListener(MFA_COMMITTED, mfa);
      window.removeEventListener(STORAGE_CONFIGURATION, config);
      window.removeEventListener("online", online);
      window.removeEventListener("offline", offline);
      window.removeEventListener("focus", resume);
      window.removeEventListener("pageshow", resume);
      document.removeEventListener("visibilitychange", visible);
    };
  }, [enabled]);
}
