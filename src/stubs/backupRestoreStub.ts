// Renderer-only archive metadata and staging. No disk restore or cryptography.
import type { BackupEntryInfo, BackupManifest, BackupRange } from "../lib/backup";
import { hasReviewableFiles, legacyBrowserMember, restoreKind } from "../lib/backupRestore";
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

export function backupRestoreStub(command: string, args: Record<string, unknown>): unknown {
  const stored = archives();
  if (command === "backup_list_history") return localHistory(stored);
  if (command === "backup_delete_item") {
    const row = localHistory(stored).find(item => item.fileName === args.fileName);
    if (!row) throw new Error("Preview archive is unavailable");
    delete stored[row.filePath];
    localStorage.setItem(archivesKey, JSON.stringify(stored));
    return;
  }
  const path = typeof args.path === "string" ? args.path : "";
  const archive = stored[path];
  if (!archive) throw new Error("Preview archive is unavailable; create a local backup first");
  if (archive.encrypted) throw new Error("Encrypted archive verification requires native testing");
  if (!hasReviewableFiles(archive.manifest)) throw new Error("Invalid preview backup inventory");
  // A deterministic metadata comparison is enough for the renderer model.
  // Only Native authenticates archive bytes and computes their real digest.
  const reviewId = JSON.stringify(archive.manifest);
  if (command === "backup_inspect") return { ...archive.manifest, reviewId };
  if (command !== "backup_stage_restore") throw new Error("Unsupported preview restore operation");
  const vault = loadStubVault();
  if (vault.state !== "empty") {
    if (typeof args.vaultPassword !== "string" || !args.vaultPassword.trim()) throw new Error("VAULT_PASSWORD_REQUIRED");
    if (args.vaultPassword !== vault.masterPassword) throw new Error("VAULT_BAD_PASSWORD");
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
