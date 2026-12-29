import type { BackupManifest } from "./backup";
import { invoke } from "@tauri-apps/api/core";

const member = "databases/orchestration.db";
export const changedReview = "orchestration.agentRestoreReviewChanged";

export function agentRestoreError(message: string) {
  switch (message) {
    case "AGENT_RESTORE_REVIEW_CHANGED": return changedReview;
    case "AGENT_RESTORE_MAIN_REQUIRED": return "orchestration.agentRestoreMainRequired";
    case "AGENT_SAFETY_COPY_REVIEW_REQUIRED": return "orchestration.windowsSafetyCopyReview";
    case "AGENT_SAFETY_COPY_UNVERIFIED": return "orchestration.agentRestoreUnsafe";
    case "AGENT_RESTORE_ALREADY_PENDING": return "orchestration.agentRestorePending";
    default: return null;
  }
}

export function validRestorePreview(meta: BackupManifest) {
  const entries = meta.files.filter((item) => item.path === member);
  if (entries.length === 0) return meta.agentRestoreReview === undefined;
  return entries.length === 1 && typeof meta.agentRestoreReview === "string"
    && /^[0-9a-f]{32}$/.test(meta.agentRestoreReview);
}

// Withdrawal releases one in-memory ticket. It never reads the file, checks
// a password, stages data or withdraws a replacement archive's review.
export function withdrawAgentReview(path: string, token?: string) {
  if (token && /^[0-9a-f]{32}$/.test(token)) {
    void invoke("backup_inspect", { path, password: null, withdrawAgentReview: token }).catch(() => {
      // The writer may already be closed. Reviews also expire at the writer.
    });
  }
}
