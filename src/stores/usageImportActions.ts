import { fields } from "../lib/orchestration/workerOperation";
import { orchestrationRequest } from "../lib/orchestration/ipc";
import {
  activeImport, resumable, validProgress, validReport, validReview, type ImportProgress, type UsageScanReport, type UsageScanState,
} from "../lib/orchestration/usageImport";
import { useVaultStore } from "./vaultStore";

interface State {
  generation: string;
  connected: boolean;
  windowLabel: string;
  usageScan: UsageScanState | null;
  capabilities: string[];
  fetchUsageSummary: () => Promise<unknown>;
}

export interface UsageImportActions {
  scanUsageDirectory: (directory: string, provider?: string, resume?: ImportProgress, directoryReview?: string) => Promise<UsageScanReport | null>;
  cancelUsageScan: () => Promise<boolean>;
}

function unlocked(epoch: number) {
  const vault = useVaultStore.getState();
  return vault.state !== "locked" && !vault.transitionPending && !vault.requiresUnlock && vault.securityEpoch === epoch;
}

export function usageImportActions(
  set: (change: { usageScan: UsageScanState | null; error?: string | null }) => void,
  get: () => State,
): UsageImportActions {
  // The path lives in memory across Settings reopen. Drop it even if the
  // panel is currently closed when the Vault changes.
  const unsubscribe = useVaultStore.subscribe((vault, prior) => {
    if (vault.securityEpoch !== prior.securityEpoch || vault.requiresUnlock || vault.transitionPending || vault.state === "locked") {
      if (get().usageScan) set({ usageScan: null });
    }
  });
  import.meta.hot?.dispose(unsubscribe);
  return {
    scanUsageDirectory: async (directory, provider = "auto", resume, directoryReview) => {
      const trimmed = directory.trim();
      const initial = get();
      const epoch = useVaultStore.getState().securityEpoch;
      if (!trimmed || !initial.connected || !unlocked(epoch) || activeImport(initial.usageScan?.phase)
        || !["auto", "claude", "codex"].includes(provider)) return null;
      if (initial.capabilities.includes("usage.import.source") && (directory !== trimmed || !validReview(directoryReview))) return null;
      if (resume && (!initial.capabilities.includes("usage.import.progress") || !validProgress(resume)
        || !resumable(resume.phase) || provider !== resume.provider)) return null;
      const requestId = "usage-scan-" + crypto.randomUUID();
      const isCurrent = () => get().generation === initial.generation && get().windowLabel === initial.windowLabel
        && get().usageScan?.requestId === requestId && unlocked(epoch);
      const target = { requestId, directory: trimmed, epoch, windowLabel: initial.windowLabel };
      set({ usageScan: { ...target, phase: "running", waiting: true, continuation: !!resume }, error: null });
      const resp = await orchestrationRequest<UsageScanReport>("usage.scan", {
        directory: trimmed, provider, ...(directoryReview ? { directoryReview } : {}), ...(resume ? { resumeTicket: resume.ticket } : {}),
      }, requestId);
      if (!isCurrent()) {
        if (get().usageScan?.requestId === requestId) set({ usageScan: null });
        return null;
      }
      const legacy = !initial.capabilities.includes("usage.import.progress");
      if (resp?.requestId !== requestId || resp.ok !== true || !validReport(resp.result, legacy)) {
        const sourceChanged = resp?.requestId === requestId && resp.ok === false
          && resp.error?.messageKey === "orch.error.scanSourceChanged";
        set({ usageScan: { ...target, phase: "failed", sourceChanged } });
        return null;
      }
      const report = resp.result;
      set({ usageScan: { ...target, phase: report.cancelled ? "cancelled" : "completed", report } });
      await get().fetchUsageSummary();
      return isCurrent() ? report : null;
    },

    cancelUsageScan: async () => {
      const initial = get();
      const scan = initial.usageScan;
      if (!scan || scan.phase !== "running" || scan.windowLabel !== initial.windowLabel || !unlocked(scan.epoch)) return false;
      set({ usageScan: { ...scan, phase: "cancelling", cancelFailed: false, cancelPending: true } });
      const requestId = "usage-cancel-" + crypto.randomUUID();
      const resp = await orchestrationRequest<{ cancelRequested: boolean }>("usage.scan_cancel", {
        scanRequestId: scan.requestId,
      }, requestId);
      const current = get();
      if (initial.generation !== current.generation || initial.windowLabel !== current.windowLabel || !unlocked(scan.epoch)
        || current.usageScan?.requestId !== scan.requestId || current.usageScan.phase !== "cancelling") return false;
      if (resp?.requestId !== requestId || resp.ok !== true || !fields(resp.result, 1) || resp.result?.cancelRequested !== true) {
        set({ usageScan: { ...scan, phase: "running", cancelFailed: true } });
        return false;
      }
      set({ usageScan: { ...current.usageScan, cancelPending: false } });
      // A cancellation acknowledgement alone cannot stand in for a final
      // committed batch report. The original call or its durable status wins.
      return true;
    },
  };
}
