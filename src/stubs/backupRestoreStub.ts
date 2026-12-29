// Renderer-only archive metadata and staging. No disk restore or cryptography.
import type { BackupManifest, BackupRange } from "../lib/backup";
import { previewPreviousAgents } from "./backupPreviousAgents";
import { loadStubVault } from "./commands/vault";

const archivesKey = "taomni.stub.backup.archives.v1";
const stagedKey = "taomni.stub.backup.staged.v1";
type Archives = Record<string, { manifest: BackupManifest; encrypted: boolean }>;

function archives(): Archives {
  return JSON.parse(localStorage.getItem(archivesKey) ?? "{}");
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
  const recover = fixture === "staged" || permissions;
  const review = recover || fixture === "windows";
  const archive = archives()[path];
  if (!archive) throw new Error("Preview archive is unavailable; create a local backup first");
  if (archive.encrypted) throw new Error("Encrypted archive verification requires native testing");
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
    return { ...archive.manifest, agentRestoreReview: token,
      ...(recover ? { agentStagingRecovery: { id: recovery, files: archive.manifest.files.length + 1, bytes: "4096" } } : {}),
      files: [...archive.manifest.files,
      { path: "databases/orchestration.db", sha256: "1".repeat(64), sizeBytes: 4096 }] };
  }
  if (command === "backup_inspect") return archive.manifest;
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
      throw new Error(permissions ? "AGENT_STAGING_PRIVACY_REVIEW_REQUIRED" : "AGENT_STAGING_UNVERIFIED");
    }
    throw new Error("AGENT_RESTORE_REVIEW_CHANGED");
  }
  localStorage.setItem(stagedKey, JSON.stringify({ path, manifest: archive.manifest }));
  return { manifest: archive.manifest, restartRequired: true, message: "Preview restore staged; native apply is not simulated" };
}
