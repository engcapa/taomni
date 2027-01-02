import { useCallback, useEffect, useRef, useState } from "react";
import { useT } from "../../../lib/i18n";
import type { Dataset, Space } from "../../../lib/storage";
import { security, securityError } from "../../../lib/storageSecurity";
import { useVaultStore, vaultSessionIsCurrent } from "../../../stores/vaultStore";
import { Button } from "../../ui/Button";
import { VaultUnlockDialog } from "../../vault/VaultUnlockDialog";
import { VaultSetupDialog } from "../../vault/VaultSetupDialog";
import { RecoveryDialog, type DisplayedRecovery } from "./RecoveryDialog";
import { SecurityDialog } from "./SecurityDialog";
import type { Task } from "./StoragePanel";

export function ProjectRecovery({ item, disabled, run }: { item: Dataset | Space; disabled: boolean; run: Task }) {
  const t = useT();
  const trigger = useRef<HTMLButtonElement>(null);
  const stamp = useRef(0);
  const [step, setStep] = useState<"empty" | "locked" | "verify">();
  const [recovery, setRecovery] = useState<DisplayedRecovery>();
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const epoch = useVaultStore((s) => s.securityEpoch);
  const kind = "kind" in item ? item.kind : "files";
  const scope = item.managed ? "store" : kind;
  const id = item.managed ?? item.id;
  const title = t(item.managed ? "centralStorage.sharedReveal" : "centralStorage.revealCode");
  const label = [t("centralStorage." + kind), item.connection, item.folder, id,
    t(item.managed ? "centralStorage.sharedScope" : "centralStorage.independent")].join(" · ");
  const clear = useCallback(() => {
    ++stamp.current;
    setStep(undefined);
    setError("");
    setRecovery(undefined);
  }, []);
  useEffect(() => {
    const hidden = () => { if (document.hidden) clear(); };
    const release = useVaultStore.subscribe((s) => {
      if (s.transitionPending || s.requiresUnlock || s.state !== "unlocked" || s.securityEpoch !== epoch) clear();
    });
    window.addEventListener("blur", clear);
    document.addEventListener("visibilitychange", hidden);
    return () => {
      ++stamp.current;
      release();
      window.removeEventListener("blur", clear);
      document.removeEventListener("visibilitychange", hidden);
    };
  }, [clear, epoch, id]);

  function verify(password: string) {
    const token = ++stamp.current;
    const valid = () => token === stamp.current && vaultSessionIsCurrent(epoch);
    void run(async () => {
      setBusy(true);
      try {
        const result = await security(item.connection, { op: "reveal", scope, id, password });
        if (!valid()) return;
        if (result.id !== id || !Number.isFinite(result.ttl) || result.ttl <= 0) throw "RECOVERY_MISSING";
        setStep(undefined);
        setRecovery({ ...result, creating: false, label, target: trigger.current, expires: Date.now() + Math.min(30, result.ttl) * 1000 });
      } catch (e) {
        if (valid()) setError(securityError(t, e));
      } finally { setBusy(false); }
    });
  }
  return <>
    <Button ref={trigger} variant="link" data-testid={"storage-reveal-" + kind} disabled={disabled}
      onClick={() => {
        const state = useVaultStore.getState().state;
        setStep(state === "unlocked" ? "verify" : state);
      }}>{title}</Button>
    {step === "empty" && <VaultSetupDialog onCancel={clear} onSubmit={async (password) => {
      await useVaultStore.getState().init(password); setStep("verify");
    }} />}
    {step === "locked" && <VaultUnlockDialog onCancel={clear} onSubmit={async (password) => {
      await useVaultStore.getState().unlock(password); setStep("verify");
    }} />}
    {step === "verify" && <SecurityDialog title={title} submitLabel={title} busy={busy} error={error} onCancel={clear}
      returnFocus={trigger.current} onSubmit={({ password }) => verify(password)}>{label}</SecurityDialog>}
    {recovery && <RecoveryDialog recovery={recovery} close={clear} create={clear} />}
  </>;
}
