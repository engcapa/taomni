import type { BackupInspection, BackupManifest, StageRestoreResult } from "./backup";

export const legacyBrowserMember = "browser/portable-v1.json";

export function hasReviewableFiles(manifest: BackupManifest) {
  if (!Array.isArray(manifest?.files)) return false;
  const paths = new Set<string>();
  for (const file of manifest.files) {
    if (!file || typeof file.path !== "string" || !file.path ||
        !Number.isSafeInteger(file.sizeBytes) || file.sizeBytes < 0 || typeof file.sha256 !== "string" ||
        !/^[0-9a-f]{64}$/i.test(file.sha256)) return false;
    // Native rejects case-insensitive collisions. Only the exact historical
    // member can be reviewed without a writable restore destination.
    const key = file.path.toLowerCase();
    if (paths.has(key) || file.path.includes("\\") ||
        (key.startsWith("browser/") && file.path !== legacyBrowserMember)) return false;
    paths.add(key);
  }
  return true;
}

export function restoreKind(manifest: BackupManifest) {
  if (!manifest.files.some(file => file.path === legacyBrowserMember)) return "ordinary";
  return manifest.files.length === 1 ? "verify" : "mixed";
}

// Both native operations return the original inventory, even when the pending
// transaction contains only its applicable subset. JSON property order may
// differ between the flattened inspection and the nested staging result.
function sameValue(left: unknown, right: unknown): boolean {
  if (left === right) return true;
  if (left === null || right === null || typeof left !== "object" || typeof right !== "object") return false;
  if (Array.isArray(left)) {
    return Array.isArray(right) && left.length === right.length &&
      left.every((item, index) => sameValue(item, right[index]));
  }
  if (Array.isArray(right)) return false;
  const entries = Object.entries(left);
  return entries.length === Object.keys(right).length && entries.every(([key, value]) =>
    Object.hasOwn(right, key) && sameValue(value, (right as Record<string, unknown>)[key]),
  );
}

/** Reject a missing or contradictory receipt before claiming success or restarting. */
export function restoreOutcome(inspection: BackupInspection, receipt: StageRestoreResult) {
  const { reviewId, ...reviewed } = inspection;
  if (!reviewId || !receipt || !sameValue(reviewed, receipt.manifest)) return "uncertain";
  if (restoreKind(inspection) === "verify") {
    return receipt.restartRequired === false ? "verified" : "uncertain";
  }
  return receipt.restartRequired === true ? "staged" : "uncertain";
}
