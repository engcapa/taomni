import { fields } from "../lib/orchestration/workerOperation";
import { orchestrationRequest } from "../lib/orchestration/ipc";
import {
  activeImport, resumable, validProgress, validReport, validReview, type ImportProgress, type UsageScanReport, type UsageScanState,
} from "../lib/orchestration/usageImport";
import { importAllowed, observeImportOwner, type ImportOwner, type WatchImport } from "./usageImportOwner";
import { useVaultStore } from "./vaultStore";

interface State {
  generation: string;
  connected: boolean;
  subscriptionId: string | null;
  importOwner: ImportOwner;
  windowLabel: string;
  usageScan: UsageScanState | null;
  capabilities: string[];
  fetchUsageSummary: () => Promise<unknown>;
}

export interface UsageImportActions {
  importOwner: ImportOwner;
  scanUsageDirectory: (directory: string, provider?: string, resume?: ImportProgress, directoryReview?: string) => Promise<UsageScanReport | null>;
  cancelUsageScan: () => Promise<boolean>;
}

export function usageImportActions(
  set: (change: { usageScan: UsageScanState | null; error?: string | null; importOwner?: ImportOwner }) => void,
  get: () => State,
  subscribe: WatchImport,
): UsageImportActions {
  return {
    importOwner: observeImportOwner(set, get, subscribe),
    scanUsageDirectory: async (directory, provider = "auto", resume, directoryReview) => {
      const trimmed = directory.trim();
      const initial = get();
      const epoch = useVaultStore.getState().securityEpoch;
      if (!trimmed || !importAllowed(initial, initial.importOwner) || activeImport(initial.usageScan?.phase)
        || !["auto", "claude", "codex"].includes(provider)) return null;
      if (initial.capabilities.includes("usage.import.source")) {
        if (directory !== trimmed || !validReview(directoryReview)) return null;
      } else if (directoryReview !== undefined) return null;
      if (resume && (!initial.capabilities.includes("usage.import.progress") || !validProgress(resume)
        || !resumable(resume.phase) || provider !== resume.provider)) return null;
      const requestId = "usage-scan-" + crypto.randomUUID();
      const isCurrent = () => get().generation === initial.generation && get().windowLabel === initial.windowLabel
        && get().usageScan?.requestId === requestId && importAllowed(get(), initial.importOwner);
      const target = { requestId, directory: trimmed, epoch, windowLabel: initial.windowLabel };
      set({ usageScan: { ...target, phase: "running", waiting: true, continuation: !!resume }, error: null });
      if (!isCurrent()) return null;
      const resp = await orchestrationRequest<UsageScanReport>("usage.scan", {
        directory: trimmed, provider, ...(directoryReview ? { directoryReview } : {}), ...(resume ? { resumeTicket: resume.ticket } : {}),
      }, requestId);
      if (!isCurrent()) return null;
      const legacy = !initial.capabilities.includes("usage.import.progress");
      if (resp?.requestId !== requestId || resp.ok !== true || !validReport(resp.result, legacy)) {
        const sourceChanged = resp?.requestId === requestId && resp.ok === false
          && resp.error?.messageKey === "orch.error.scanSourceChanged";
        set({ usageScan: { ...target, phase: "failed", sourceChanged } });
        return null;
      }
      const report = resp.result;
      set({ usageScan: { ...target, phase: report.cancelled ? "cancelled" : "completed", report } });
      if (isCurrent()) await get().fetchUsageSummary();
      return isCurrent() ? report : null;
    },

    cancelUsageScan: async () => {
      const initial = get();
      const scan = initial.usageScan;
      if (!scan || scan.phase !== "running" || scan.windowLabel !== initial.windowLabel
        || !importAllowed(initial, initial.importOwner) || scan.epoch !== useVaultStore.getState().securityEpoch) return false;
      set({ usageScan: { ...scan, phase: "cancelling", cancelFailed: false, cancelPending: true } });
      if (!importAllowed(get(), initial.importOwner) || get().usageScan?.requestId !== scan.requestId) return false;
      const requestId = "usage-cancel-" + crypto.randomUUID();
      const resp = await orchestrationRequest<{ cancelRequested: boolean }>("usage.scan_cancel", {
        scanRequestId: scan.requestId,
      }, requestId);
      const current = get();
      if (initial.generation !== current.generation || initial.windowLabel !== current.windowLabel || !importAllowed(current, initial.importOwner)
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
