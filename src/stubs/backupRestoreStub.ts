// Renderer-only archive metadata and staging. No disk restore or cryptography.
import type { BackupEntryInfo, BackupManifest, BackupRange } from "../lib/backup";
import { hasReviewableFiles, legacyBrowserMember, restoreKind } from "../lib/backupRestore";
import { previewPreviousAgents } from "./backupPreviousAgents";
import { loadStubVault } from "./commands/vault";

const archivesKey = "taomni.stub.backup.archives.v1";
const stagedKey = "taomni.stub.backup.staged.v1";
type Archives = Record<string, { manifest: BackupManifest; encrypted: boolean }>;

function archives(): Archives {
  return JSON.parse(localStorage.getItem(archivesKey) ?? "{}");
}

function localHistory(stored: Archives): BackupEntryInfo[] {
  const result: BackupEntryInfo[] = [];
  for (const [filePath, { manifest, encrypted }] of Object.entries(stored)) {
    const match = /^\/preview\/backups\/([^/\\]+\.taobak)$/.exec(filePath);
    if (!match) continue;
    result.push({
      fileName: match[1], filePath, isEncrypted: encrypted, modifiedAt: manifest.createdAt,
      sizeBytes: manifest.files.reduce((sum, entry) => sum + entry.sizeBytes, 0),
    });
  }
  return result.sort((a, b) => b.modifiedAt - a.modifiedAt);
}

export function rememberBackupPreview(path: string, range: BackupRange, encrypted: boolean): void {
  const options = range.customOptions;
  const mfa = JSON.parse(localStorage.getItem("taomni.stub.mfa.v1") ?? "null");
  const includeMfa = (range.scope !== "custom" || options?.includeMfa === true) && !!mfa?.accounts?.length;
  const includeVault = includeMfa || range.scope !== "custom" || options?.includeVault === true;
  const names = [includeVault && "databases/vault.db", includeMfa && "databases/mfa.db"].filter((name): name is string => !!name);
  const manifest: BackupManifest = {
    formatVersion: 1, appName: "Taomni", appVersion: "browser-preview", createdAt: Date.now(),
    backupScope: range.scope, encrypted,
    files: names.map((name) => ({ path: name, sizeBytes: 0, sha256: "0".repeat(64) })),
  };
  localStorage.setItem(archivesKey, JSON.stringify({ ...archives(), [path]: { manifest, encrypted } }));
}

// An explicit browser-only sequence to check refusal and re-inspection.
// No real filesystem permissions or restore result are simulated.
let warned = false;
let sharedStage: string | undefined;
let pending: { path: string; token: string; recovery?: string } | null = null;

export function backupRestoreStub(command: string, args: Record<string, unknown>): unknown {
  if (args.agentPrevious !== undefined) {
    if (command !== "backup_inspect" || loadStubVault().state === "locked") throw new Error("AGENT_PREVIOUS_UNAVAILABLE");
    return previewPreviousAgents(args);
  }
  const path = typeof args.path === "string" ? args.path : "";
  if (command === "backup_inspect" && args.withdrawAgentReview !== undefined) {
    if (pending?.path === path && pending.token === args.withdrawAgentReview) pending = null;
    return null;
  }
  const fixture = new URLSearchParams(window.location.search).get("agentRestoreFixture");
  const permissions = fixture === "staged-privacy";
  const uncertain = fixture === "staged-uncertain";
  const recover = fixture === "staged" || permissions || uncertain;
  const review = recover || fixture === "windows";
  const stored = archives();
  if (command === "backup_list_history") return localHistory(stored);
  if (command === "backup_delete_item") {
    const row = localHistory(stored).find(item => item.fileName === args.fileName);
    if (!row) throw new Error("Preview archive is unavailable");
    delete stored[row.filePath];
    localStorage.setItem(archivesKey, JSON.stringify(stored));
    return;
  }
  const archive = stored[path];
  if (!archive) throw new Error("Preview archive is unavailable; create a local backup first");
  if (archive.encrypted) throw new Error("Encrypted archive verification requires native testing");
  if (!hasReviewableFiles(archive.manifest)) throw new Error("Invalid preview backup inventory");
  // A deterministic metadata comparison is enough for the renderer model.
  // Only Native authenticates archive bytes and computes their real digest.
  const reviewId = JSON.stringify(archive.manifest);
  if (command === "backup_inspect" && review) {
    // Independent examples for the initial refusal and later ACL drift.
    // The fixture never invokes a CLI or applies the restore.
    if (permissions && sharedStage !== path) {
      sharedStage = path;
      pending = null;
      throw new Error("AGENT_STAGING_PRIVACY_REVIEW_REQUIRED");
    }
    if (!warned && !recover) {
      warned = true;
      throw new Error("AGENT_SAFETY_COPY_REVIEW_REQUIRED");
    }
    const token = crypto.randomUUID().replaceAll("-", "");
    const recovery = recover ? crypto.randomUUID().replaceAll("-", "") : undefined;
    pending = { path, token, recovery };
    return { ...archive.manifest, reviewId, agentRestoreReview: token,
      ...(recover ? { agentStagingRecovery: { id: recovery, files: archive.manifest.files.length + 1, bytes: "4096" } } : {}),
      files: [...archive.manifest.files,
      { path: "databases/orchestration.db", sha256: "1".repeat(64), sizeBytes: 4096 }] };
  }
  if (command === "backup_inspect") return { ...archive.manifest, reviewId };
  if (command !== "backup_stage_restore") throw new Error("Unsupported preview restore operation");
  const vault = loadStubVault();
  if (vault.state !== "empty") {
    if (typeof args.vaultPassword !== "string" || !args.vaultPassword.trim()) throw new Error("VAULT_PASSWORD_REQUIRED");
    if (args.vaultPassword !== vault.masterPassword) throw new Error("VAULT_BAD_PASSWORD");
  }
  if (review || args.agentRestoreReview !== undefined || args.agentStagingRecovery !== undefined) {
    if (!pending || pending.token !== args.agentRestoreReview || pending.path !== path) {
      throw new Error("AGENT_RESTORE_MAIN_REQUIRED");
    }
    const prior = pending;
    pending = null;
    if (prior.recovery && args.agentStagingRecovery === prior.recovery) {
      // A transport error can mention a password code after the consent
      // has been consumed. It provides no evidence that staging failed.
      if (uncertain) throw new Error("Missing receipt after VAULT_BAD_PASSWORD");
      throw new Error(permissions ? "AGENT_STAGING_PRIVACY_REVIEW_REQUIRED" : "AGENT_STAGING_UNVERIFIED");
    }
    throw new Error("AGENT_RESTORE_REVIEW_CHANGED");
  }
  if (args.reviewId !== undefined && args.reviewId !== reviewId) throw new Error("BACKUP_REVIEW_CHANGED");
  const { manifest } = archive;
  if (restoreKind(manifest) === "verify") {
    return { manifest, restartRequired: false, message: "Preview inventory checked. No files changed." };
  }
  const files = manifest.files.filter(file => file.path !== legacyBrowserMember);
  localStorage.setItem(stagedKey, JSON.stringify({ path, manifest: { ...manifest, files } }));
  return { manifest: archive.manifest, restartRequired: true, message: "Preview restore staged; native apply is not simulated" };
}
