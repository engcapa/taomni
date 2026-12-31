import { fields, uuid } from "./workerOperation";

export interface ObjectPath {
  name: string;
  segments: string[];
  kind: "integer" | "boolean";
}

export interface ObjectPathSelection {
  versionId: string;
  etag: string;
  select: ObjectPath[];
}

export function validFieldName(s: unknown): s is string {
  return typeof s === "string" && /^[a-z][a-z0-9_]{0,31}$/.test(s) && !s.endsWith("_") && !s.includes("__")
    && !/(secret|token|password|passwd|passcode|credential|cookie|auth|private|otp|session|apikey|api_key|signature|seed|recovery|constructor|prototype)/.test(s)
    && !s.split("_").some((piece) => ["pin", "key", "code", "pw", "pwd", "sms", "mfa", "jwt"].includes(piece));
}

export function validJsonKey(key?: string) {
  return typeof key === "string" && key.endsWith(".json") && key.split("/").every((part) =>
    !part.startsWith(".") && !/^(id_rsa|id_ecdsa|id_ed25519|credentials|authorized_keys|secrets\.json|kubeconfig|netrc|credentials\.json|passwd|shadow)$/i.test(part)
    && !/\.(pem|p12|pfx|key|jks|kdbx|env|keystore)$/i.test(part));
}

function fixedVersion(provider: string, { versionId: id, etag }: ObjectPathSelection) {
  if (typeof id !== "string" || typeof etag !== "string") return false;
  if (provider === "azure") {
    if (!/^"0x[0-9A-F]{15,16}"$/.test(etag) || !/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{7}Z$/.test(id)) return false;
    const instant = id.slice(0, 23) + "Z";
    const parsed = new Date(instant);
    return Number.isFinite(parsed.valueOf()) && parsed.toISOString() === instant;
  }
  if (!/^"[0-9a-f]{32}"$/.test(etag)) return false;
  return provider === "minio" ? uuid(id) : provider === "aws" && /^[A-Za-z0-9._~+/=-]{8,256}$/.test(id);
}

export function validPaths(provider: string, selection?: ObjectPathSelection) {
  if (!selection || !fields(selection, 3) || !fixedVersion(provider, selection)) return false;
  const rows = selection.select;
  if (!Array.isArray(rows) || rows.length < 1 || rows.length > 16) return false;
  const seen: string[] = [];
  let previous = "";
  for (const row of rows) {
    if (!fields(row, 3) || !validFieldName(row.name) || row.name <= previous
      || (row.kind !== "integer" && row.kind !== "boolean") || !Array.isArray(row.segments)
      || row.segments.length < 2 || row.segments.length > 4 || !Array.from(row.segments).every(validFieldName)) return false;
    // The segment grammar excludes dots, so this separator is unambiguous.
    const path = row.segments.join(".") + ".";
    if (seen.some((prior) => prior.startsWith(path) || path.startsWith(prior))) return false;
    seen.push(path);
    previous = row.name;
  }
  return true;
}
