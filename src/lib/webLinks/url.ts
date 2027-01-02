/** The Core link client accepts complete HTTP(S) destinations only.
 * Search templates and address-bar classification are separate concerns. */
import { literalAddress } from "./literalAddress";
import { MAX_URL_LENGTH } from "./limits";

export type AddressErrorReason =
  | "empty"
  | "control"
  | "too-long"
  | "unsupported-scheme"
  | "credentials"
  | "missing-host"
  | "reserved-address"
  | "invalid";

const RESERVED_HOSTS = new Set([
  "tauri.localhost",
  "ipc.localhost",
  "asset.localhost",
  "taomni.localhost",
  "taomni-plugin.localhost",
  "taomni-preview.localhost",
  "wry.localhost",
  "plugin.localhost",
]);

const DEFAULT_RESERVED_LOCAL_PORTS = new Set([1980]);

/** Test hook: reserve local control ports in addition to 1980. */
export function setReservedLocalPorts(ports: Iterable<number>): void {
  reservedLocalPorts = new Set([1980, ...Array.from(ports).filter((port) => Number.isInteger(port) && port > 0 && port < 65536)]);
}
let reservedLocalPorts = new Set(DEFAULT_RESERVED_LOCAL_PORTS);

function isReservedHost(host: string): boolean {
  const normalized = host.toLowerCase().replace(/\.+$/, "");
  if (normalized === "169.254.169.254" || normalized === "metadata.google.internal") return true;
  if (RESERVED_HOSTS.has(normalized)) return true;
  return normalized.endsWith(".taomni.localhost") || normalized.endsWith(".tauri.localhost");
}

export function isReservedAddress(url: URL): boolean {
  if (isReservedHost(url.hostname)) return true;
  const { invalid, loopback } = literalAddress(url.hostname);
  if (invalid) return true;
  if (loopback && reservedLocalPorts.has(Number(url.port || (url.protocol === "http:" ? 80 : 443)))) return true;
  return false;
}

export function validateWebUrl(raw: string): { ok: true; url: URL } | { ok: false; reason: AddressErrorReason } {
  const trimmed = raw.trim();
  if (!trimmed) return { ok: false, reason: "empty" };
  if (/[\u0000-\u001f\u007f]/.test(trimmed)) return { ok: false, reason: "control" };
  if (trimmed.length > MAX_URL_LENGTH) return { ok: false, reason: "too-long" };
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return { ok: false, reason: "invalid" };
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return { ok: false, reason: "unsupported-scheme" };
  if (parsed.username || parsed.password) return { ok: false, reason: "credentials" };
  if (!parsed.hostname) return { ok: false, reason: "missing-host" };
  if (isReservedAddress(parsed)) return { ok: false, reason: "reserved-address" };
  return { ok: true, url: parsed };
}

export function displayHost(raw: string | null | undefined): string {
  if (!raw) return "";
  try {
    return new URL(raw).hostname.toLowerCase();
  } catch {
    return "";
  }
}
