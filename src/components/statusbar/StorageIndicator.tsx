import { useEffect, useState } from "react";
import { Cloud, CloudOff, CloudAlert, CloudSync } from "lucide-react";
import { useT } from "../../lib/i18n";
import { storage, type DatasetKind, type StorageStatus } from "../../lib/storage";
import { MFA_COMMITTED, watchStorage } from "../../lib/storageSignals";
import { subscribeNotesChanges } from "../../lib/notes/notesChanges";
import { observeLinkedDocuments } from "../../lib/storageLinkedDocuments";
import { useVaultStore } from "../../stores/vaultStore";
import { openSettingsSection } from "../../lib/settingsNavigation";

export function summarize(status: StorageStatus, offline: boolean) {
  const sources = [...status.spaces, ...(status.datasets ?? [])];
  const health = sources.map((s) => status.health?.[s.id]);
  const errors = health.map((h) => h?.error);
  let pending = 0;
  sources.forEach((s, i) => {
    const local = "kind" in s && s.recovering;
    pending += Math.max(health[i]?.pending ?? 0, local ? 1 : 0);
  });
  const manual = status.datasets?.some((d) => !d.automatic) || status.spaces.some((s) => s.automatic === false);
  let label = manual ? "statusManual" : "statusReady";
  if (health.some((h) => !h)) label = "statusChecking";
  if (pending) label = "statusWaiting";
  if (status.active) label = "statusBusy";
  if (errors.some(Boolean)) label = "statusAttention";
  if (errors.includes("SYNC_PENDING")) label = "statusWaiting";
  if (errors.some((e) => e === "VAULT_LOCKED" || e === "KEY_REQUIRED")) label = "statusLocked";
  if (offline || errors.some((e) => e === "NETWORK" || e === "TIMEOUT" || e === "PROXY")) label = "statusOffline";
  if (health.some((h) => h?.conflicts) ||
    errors.some((e) => e === "CONFLICT" || e === "LINK_DIVERGED" || e === "MULTIPLE_HEADS" || e === "STALE_BASE")) label = "statusConflict";
  if (errors.includes("AUTH_REQUIRED") || sources.some((s) => !s.available)) label = "statusAuth";
  return { label, pending };
}

export function StorageIndicator() {
  const t = useT();
  const [status, setStatus] = useState<StorageStatus>();
  const [offline, setOffline] = useState(!navigator.onLine);
  useEffect(() => {
    let disposed = false;
    let generation = 0;
    let current: StorageStatus | undefined;
    const wake = () => void storage.wake().catch(() => {});
    async function refresh(requestPass = false) {
      const id = ++generation;
      try {
        const next = await storage.status();
        if (!next || disposed || id !== generation) return;
        current = next;
        setStatus(next);
        if (requestPass && (next.spaces.length || next.datasets?.length)) wake();
      } catch { /* The shell may predate the native service during startup. */ }
    }
    const changed = (kind: DatasetKind) => {
      if (!current?.datasets?.some((d) => d.kind === kind && d.automatic)) return;
      void storage.wake(kind).catch(() => {});
    };
    const releaseFiles = observeLinkedDocuments(() => {
      if (current?.spaces.some((s) => s.automatic)) wake();
    });
    const mfa = () => changed("totp");
    const online = () => { setOffline(false); void refresh(true); };
    const disconnected = () => setOffline(true);
    const unwatch = watchStorage((early) => void refresh(early));
    const releaseVault = useVaultStore.subscribe((next, prior) => {
      if (next.state === "unlocked" && prior.state !== "unlocked") void refresh(true);
    });
    const unsubscribe = subscribeNotesChanges(() => changed("notes"));
    window.addEventListener(MFA_COMMITTED, mfa);
    window.addEventListener("online", online);
    window.addEventListener("offline", disconnected);
    void refresh(true);
    return () => {
      disposed = true;
      unwatch();
      releaseFiles();
      releaseVault();
      unsubscribe();
      window.removeEventListener(MFA_COMMITTED, mfa);
      window.removeEventListener("online", online);
      window.removeEventListener("offline", disconnected);
    };
  }, []);
  if (!status || (!status.spaces.length && !status.datasets?.length)) return null;
  const { label, pending } = summarize(status, offline);
  const warning = ["statusAttention", "statusOffline", "statusAuth", "statusLocked", "statusConflict"].includes(label);
  const Icon = label === "statusOffline" ? CloudOff : warning ? CloudAlert : status.active ? CloudSync : Cloud;
  return <button type="button" data-testid="storage-indicator" data-state={label}
    title={t("centralStorage.title")} onClick={() => openSettingsSection("central-storage")}
    className={`flex min-h-6 shrink-0 items-center gap-1 focus-visible:keyboard-outline ${warning ? "text-ui-warning" : ""}`}>
    <Icon size={14} aria-hidden="true" />
    <span aria-live="polite">{t("centralStorage." + label)}{pending > 0 && " · " + t("centralStorage.queue") + " " + pending}</span>
  </button>;
}
