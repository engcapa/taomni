// Read-only legacy scalar evidence; no browser IPC or storage globals.
export const LEGACY_MARKER_KEY = "taomni.browser.localHtmlMigrated.v1";
export const LEGACY_FILE_OPEN_KEY = "taomni.fileOpen.preferences.v1";

const MARKER_LIMIT = 64 * 1024;
const FILE_OPEN_LIMIT = 1024 * 1024;

export type LegacyEvidence<T> =
  | { kind: "missing" | "invalid" | "unreadable" }
  | { kind: "value"; value: T };

export type LegacyMigrationMarker =
  | { kind: "none" | "failed" }
  | { kind: "committed"; owner?: string; revision: number; scriptsInvalid: boolean };

type ReadItem = (key: string) => string | null;

const reasonsAllowed = new Set([
  "legacy-corrupt",
  "scripts-invalid",
  "network-invalid",
  "proxy-mode-invalid",
  "proxy-invalid",
  "proxy-incomplete",
  "proxy-password-ref-dropped",
  "proxy-password-ref-missing",
  "conflict",
  "read-failed",
  "write-failed",
  "permission-denied",
]);

// JSON.parse has already established syntactic validity and a root object.
// Compare decoded top-level keys; nested preferences cannot masquerade as scalars.
function hasDuplicateTopLevelKeys(raw: string): boolean {
  const seen = new Set<string>();
  let depth = 0;
  let expectKey = false;
  for (let i = 0; i < raw.length; i++) {
    const char = raw[i];
    if (char === '"') {
      const start = i;
      while (++i < raw.length) {
        if (raw[i] === "\\") {
          i++;
          continue;
        }
        if (raw[i] === '"') break;
      }
      if (depth === 1 && expectKey) {
        const key = JSON.parse(raw.slice(start, i + 1)) as string;
        if (seen.has(key)) return true;
        seen.add(key);
        expectKey = false;
      }
      continue;
    }
    if (char === "{" || char === "[") {
      depth++;
      if (depth === 1) expectKey = true;
    } else if (char === "}" || char === "]") {
      depth--;
    } else if (char === "," && depth === 1) {
      expectKey = true;
    }
  }
  return false;
}

function observeObject(
  getItem: ReadItem,
  key: string,
  max: number,
): LegacyEvidence<Record<string, unknown>> {
  let raw: string | null;
  try {
    raw = getItem(key);
  } catch {
    return { kind: "unreadable" };
  }
  if (raw === null) return { kind: "missing" };
  if (typeof raw !== "string" || raw.length > max) return { kind: "invalid" };
  try {
    const parsed: unknown = JSON.parse(raw);
    if (
      parsed === null ||
      typeof parsed !== "object" ||
      Array.isArray(parsed) ||
      hasDuplicateTopLevelKeys(raw)
    ) {
      return { kind: "invalid" };
    }
    return { kind: "value", value: parsed as Record<string, unknown> };
  } catch {
    return { kind: "invalid" };
  }
}

function observeMarker(getItem: ReadItem): LegacyEvidence<LegacyMigrationMarker> {
  const observation = observeObject(getItem, LEGACY_MARKER_KEY, MARKER_LIMIT);
  if (observation.kind !== "value") return observation;
  const { version, status, reasons, owner, revision } = observation.value;
  if (
    version !== 1 ||
    !Array.isArray(reasons) ||
    !reasons.every((r: unknown) => typeof r === "string" && reasonsAllowed.has(r))
  ) {
    return { kind: "invalid" };
  }
  // Committed markers may not contradict their own status. A malformed marker
  // is evidence of uncertainty, rather than permission to re-read the old key.
  if (status === "none") {
    return reasons.length === 0 ? { kind: "value", value: { kind: "none" } } : { kind: "invalid" };
  }
  if (status === "failed") return { kind: "value", value: { kind: "failed" } };
  if (
    (status !== "migrated" && status !== "partial") ||
    (status === "migrated" && reasons.length !== 0) ||
    (status === "partial" && reasons.length === 0) ||
    reasons.some((reason: string) => ["read-failed", "write-failed", "permission-denied"].includes(reason)) ||
    typeof revision !== "number" ||
    !Number.isSafeInteger(revision) ||
    revision <= 0 ||
    (Object.hasOwn(observation.value, "owner") &&
      (typeof owner !== "string" || owner.length === 0 || owner.length > 80 || /[^A-Za-z0-9_-]/.test(owner)))
  ) {
    return { kind: "invalid" };
  }
  return {
    kind: "value",
    value: {
      kind: "committed",
      revision,
      ...(typeof owner === "string" ? { owner } : {}),
      scriptsInvalid: reasons.includes("legacy-corrupt") || reasons.includes("scripts-invalid"),
    },
  };
}

export function readLegacyFileOpenObject(getItem: ReadItem) {
  return observeObject(getItem, LEGACY_FILE_OPEN_KEY, FILE_OPEN_LIMIT);
}

function observeFileOpen(getItem: ReadItem): LegacyEvidence<boolean> {
  const observation = readLegacyFileOpenObject(getItem);
  if (observation.kind !== "value") return observation;
  if (!Object.hasOwn(observation.value, "htmlScripts")) return { kind: "missing" };
  const value = observation.value.htmlScripts;
  return typeof value === "boolean" ? { kind: "value", value } : { kind: "invalid" };
}

export function readLegacyDocumentEvidence(getItem: ReadItem): {
  marker: LegacyEvidence<LegacyMigrationMarker>;
  fileOpenScripts: LegacyEvidence<boolean>;
} {
  const marker = observeMarker(getItem);
  const needsOldKey =
    marker.kind === "missing" ||
    (marker.kind === "value" && (marker.value.kind === "none" || marker.value.kind === "failed"));
  return { marker, fileOpenScripts: needsOldKey ? observeFileOpen(getItem) : { kind: "missing" } };
}
