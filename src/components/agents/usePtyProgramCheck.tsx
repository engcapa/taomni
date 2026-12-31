import { invoke } from "@tauri-apps/api/core";
import { useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import type { PtyPreset } from "../../lib/orchestration/ptyReview";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

const messages = {
  checking: "orchestration.ptyProgramReading",
  matched: "orchestration.ptyProgramMatched",
  workerMismatch: "orchestration.ptyProgramWorker",
  cliMismatch: "orchestration.ptyProgramCli",
  unavailable: "orchestration.ptyProgramUnavailable",
} as const;
type Status = keyof typeof messages;
type Target = Pick<PtyPreset, "id" | "peerRef" | "version"> & {
  generation: string;
  subscriptionId: string;
};

function receipt(reply: unknown, target: Target): Status {
  if (!reply || typeof reply !== "object" || Array.isArray(reply)) return "unavailable";
  const data = reply as Record<string, unknown>;
  if (Object.keys(data).length !== 6 || !Object.hasOwn(data, "status")
    || !Object.entries(target).every(([key, value]) => Object.hasOwn(data, key) && data[key] === value)) {
    return "unavailable";
  }
  return data.status === "matched" || data.status === "workerMismatch" || data.status === "cliMismatch"
    ? data.status : "unavailable";
}

export function usePtyProgramCheck(preset: PtyPreset | undefined, submitting: boolean) {
  const t = useT();
  const epoch = useVaultStore((s) => s.securityEpoch);
  const generation = useOrchestrationStore((s) => s.generation);
  const subscriptionId = useOrchestrationStore((s) => s.subscriptionId);
  const key = preset && subscriptionId && generation
    ? JSON.stringify([preset, generation, subscriptionId, epoch]) : "";
  const [result, setResult] = useState<{ key: string; status: Status }>();
  const request = useRef(0);
  const pending = useRef(false);
  const action = useRef<HTMLButtonElement>(null);
  const status = key && key === result?.key ? result.status : undefined;
  useLayoutEffect(() => {
    setResult(undefined);
    pending.current = false;
    return () => { request.current += 1; };
  }, [key]);

  const verify = async () => {
    if (submitting || !key || !preset || !subscriptionId || pending.current) return;
    const { id, version, peerRef } = preset;
    const ticket = ++request.current;
    const live = () => {
      const fleet = useOrchestrationStore.getState();
      const vault = useVaultStore.getState();
      return request.current === ticket && fleet.windowLabel === "main" && fleet.connected
        && fleet.capabilities.includes("run.plan") && fleet.generation === generation
        && fleet.subscriptionId === subscriptionId && vault.securityEpoch === epoch && !vault.transitionPending
        && !vault.requiresUnlock && vault.state !== "locked"
        && fleet.ptyPresets.some((p) => JSON.stringify(p) === JSON.stringify(preset));
    };
    if (!live()) return;
    pending.current = true;
    const button = action.current;
    const focused = button && button.ownerDocument.activeElement === button;
    setResult({ key, status: "checking" });
    let outcome: Status = "unavailable";
    try {
      const reply = await invoke<unknown>("orchestration_pty_review", {
        request: { generation, subscriptionId, verifyProgram: { id, version, peerRef } },
      });
      outcome = receipt(reply, { generation, subscriptionId, id, version, peerRef });
    } catch {
      // Native error text can include host paths. Offer a local retry.
    }
    if (!live()) return;
    pending.current = false;
    setResult({ key, status: outcome });
    if (focused) requestAnimationFrame(() => {
      if (live() && button.isConnected && button.ownerDocument.activeElement === button.ownerDocument.body) {
        button.focus();
      }
    });
  };

  return {
    blocked: !!status && status !== "matched",
    control: key && <div className="space-y-1" data-testid="fleet-pty-program">
      <p>{t("orchestration.ptyProgramNote")}</p>
      <p>{t("orchestration.ptyProgramLaunch")}</p>
      <Button ref={action} disabled={submitting} busy={status === "checking"} data-testid="fleet-pty-program-check"
        onClick={() => void verify()}>{t("orchestration.ptyProgramCheck")}</Button>
      {status && <p data-testid="fleet-pty-program-status"
        role={status === "matched" || status === "checking" ? "status" : "alert"}>{t(messages[status])}</p>}
    </div>,
  };
}
