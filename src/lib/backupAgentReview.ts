import type { BackupManifest, StageRestoreResult } from "./backup";
import { invoke } from "@tauri-apps/api/core";

const member = "databases/orchestration.db";
export const changedReview = "orchestration.agentRestoreReviewChanged";

export function agentRestoreError(message: string) {
  switch (message) {
    case "AGENT_STAGING_PRIVACY_REVIEW_REQUIRED": return "orchestration.windowsStagingReview";
    case "AGENT_STAGING_UNVERIFIED": return "orchestration.agentStagingMismatch";
    case "AGENT_RESTORE_REVIEW_CHANGED": return changedReview;
    case "AGENT_RESTORE_MAIN_REQUIRED": return "orchestration.agentRestoreMainRequired";
    case "AGENT_SAFETY_COPY_REVIEW_REQUIRED": return "orchestration.windowsSafetyCopyReview";
    case "AGENT_SAFETY_COPY_UNVERIFIED": return "orchestration.agentRestoreUnsafe";
    case "AGENT_RESTORE_ALREADY_PENDING": return "orchestration.agentRestorePending";
    default: return null;
  }
}

export function validRestorePreview(meta: BackupManifest) {
  if (!meta || !Array.isArray(meta.files) || meta.files.some((file) => !file || typeof file.path !== "string")) return false;
  const entries = meta.files.filter((item) => item.path === member);
  if (entries.length === 0) return meta.agentRestoreReview === undefined && meta.agentStagingRecovery === undefined;
  if (entries.length !== 1 || typeof meta.agentRestoreReview !== "string" || !/^[0-9a-f]{32}$/.test(meta.agentRestoreReview)) return false;
  const staged = meta.agentStagingRecovery;
  if (staged === undefined) return true;
  if (!staged || typeof staged.id !== "string" || !/^[0-9a-f]{32}$/.test(staged.id)
    || staged.id === meta.agentRestoreReview || Object.keys(staged).sort().join(" ") !== "bytes files id"
    || staged.files !== meta.files.length || staged.files > 4096 || new Set(meta.files.map((f) => f.path.toLowerCase())).size !== staged.files
    || meta.files.some((f) => !Number.isSafeInteger(f.sizeBytes) || f.sizeBytes < 0
      || typeof f.sha256 !== "string" || !/^[a-f0-9]{64}$/.test(f.sha256))) return false;
  const bytes = meta.files.reduce((total, item) => total + item.sizeBytes, 0);
  return bytes > 0 && bytes <= 8 * 1024 ** 3 && String(bytes) === staged.bytes;
}

function equivalent(left: unknown, right: unknown): boolean {
  if (left === right) return true;
  if (!left || !right || typeof left !== "object" || typeof right !== "object" || Array.isArray(left) !== Array.isArray(right)) return false;
  const keys = Object.keys(left);
  return keys.length === Object.keys(right).length && keys.every((key) =>
    Object.hasOwn(right, key) && equivalent(Reflect.get(left, key), Reflect.get(right, key)));
}

export function matchesAgentReceipt(confirmed: BackupManifest, result: StageRestoreResult) {
  if (!result || result.restartRequired !== true || !result.manifest || typeof result.message !== "string"
    || Object.keys(result).sort().join(" ") !== "manifest message restartRequired") return false;
  const saved = { ...confirmed };
  delete saved.agentRestoreReview;
  delete saved.agentStagingRecovery;
  return equivalent(saved, result.manifest);
}

// Withdrawal releases one in-memory ticket. It never reads the file, checks
// a password, stages data or withdraws a replacement archive's review.
export function withdrawAgentReview(path: string, token?: string) {
  if (typeof token === "string" && /^[0-9a-f]{32}$/.test(token)) {
    void invoke("backup_inspect", { path, password: null, withdrawAgentReview: token }).catch(() => {
      // The writer may already be closed. Reviews also expire at the writer.
    });
  }
}
