import { useEffect } from "react";
import { prepareDocumentPreference } from "../../lib/openFile/documentPolicy";
import { useVaultStore } from "../../stores/vaultStore";

/** Only MainLayout starts this check. Core requests evidence after retiring
 * the legacy writers, then decides whether a future startup can migrate it. */
export function useDocumentPreferenceStartup() {
  const ready = useVaultStore(s => s.state === "unlocked" && !s.transitionPending && !s.requiresUnlock);
  const epoch = useVaultStore(s => s.securityEpoch);
  useEffect(() => {
    if (!ready) return;
    let mounted = true;
    const current = () => {
      const vault = useVaultStore.getState();
      return mounted && vault.securityEpoch === epoch && vault.state === "unlocked" &&
        !vault.requiresUnlock && !vault.transitionPending;
    };
    void prepareDocumentPreference(current).catch(() => {
      // Failure cannot enable scripts or authorize a second migration.
      // General offers an explicit retry and the next unlock can read again.
    });
    return () => { mounted = false; };
  }, [ready, epoch]);
}
