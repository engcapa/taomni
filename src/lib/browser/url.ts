import { literalAddress } from "./literalAddress";
import { MAX_URL_LENGTH } from "../webLinks/limits";

export { MAX_URL_LENGTH };
/**
 * Address-bar input, URL and search policy (design §3.1).
 *
 * Core re-validates every submitted URL and search template; this module is the
 * renderer's matching classifier so invalid input can fail in place without a
 * request and ordinary text can be submitted as a search only on Enter.
 */

export const DEFAULT_SEARCH_TEMPLATE = "https://www.bing.com/search?q={query}";
export const GOOGLE_SEARCH_TEMPLATE = "https://www.google.com/search?q={query}";
export const DUCKDUCKGO_SEARCH_TEMPLATE = "https://duckduckgo.com/?q={query}";
export const MAX_SEARCH_TEMPLATE_LENGTH = 2_048;
export const MAX_QUERY_LENGTH = 2_048;

export type SearchEngineId = "bing" | "google" | "duckduckgo" | "custom";

export const SEARCH_ENGINES: { id: Exclude<SearchEngineId, "custom">; labelKey: string; template: string }[] = [
  { id: "bing", labelKey: "browser.searchEngineBing", template: DEFAULT_SEARCH_TEMPLATE },
  { id: "google", labelKey: "browser.searchEngineGoogle", template: GOOGLE_SEARCH_TEMPLATE },
  { id: "duckduckgo", labelKey: "browser.searchEngineDuckDuckGo", template: DUCKDUCKGO_SEARCH_TEMPLATE },
];

export type AddressErrorReason =
  | "empty"
  | "control"
  | "too-long"
  | "file-path"
  | "unsupported-scheme"
  | "credentials"
  | "missing-host"
  | "reserved-address"
  | "invalid"
  | "search-template";

export type AddressDecision =
  | { kind: "navigate"; url: string }
  | { kind: "search"; url: string; query: string }
  | { kind: "error"; reason: AddressErrorReason };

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

const KNOWN_DISALLOWED_SCHEMES = new Set([
  "javascript", "data", "file", "blob", "tauri", "about", "chrome", "view-source",
  "mailto", "tel", "sms", "ftp", "ws", "wss", "taomni-preview", "taomni-plugin",
  "asset", "ipc",
]);

const DEFAULT_RESERVED_LOCAL_PORTS = new Set([1980]);

/** Test/browser-stub hook: reserve local control ports in addition to 1980. */
export function setReservedLocalPorts(ports: Iterable<number>): void {
  reservedLocalPorts = new Set([1980, ...Array.from(ports).filter((port) => Number.isInteger(port) && port > 0 && port < 65536)]);
}
let reservedLocalPorts = new Set(DEFAULT_RESERVED_LOCAL_PORTS);

function isReservedHost(host: string): boolean {
  const normalized = host.toLowerCase().replace(/\.$/, "");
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

function knownDisallowedScheme(scheme: string): boolean {
  return KNOWN_DISALLOWED_SCHEMES.has(scheme.toLowerCase());
}

function explicitSchemeOf(input: string): string | null {
  const match = /^([A-Za-z][A-Za-z0-9+.-]*):/.exec(input);
  return match ? match[1].toLowerCase() : null;
}

function looksLikeHostPort(input: string): boolean {
  const match = /^(\[[0-9a-fA-F:.]+\]|[A-Za-z0-9.-]+):([0-9]{1,5})(?:[/?#]|$)/.exec(input);
  if (!match) return false;
  const port = Number(match[2]);
  if (!Number.isInteger(port) || port <= 0 || port > 65535) return false;
  return !knownDisallowedScheme(match[1].replace(/^\[|\]$/g, ""));
}

function hostFromCandidate(input: string): string | null {
  const authority = input.split(/[/?#]/, 1)[0]?.trim();
  if (!authority) return null;
  if (authority.startsWith("[")) {
    const end = authority.indexOf("]");
    if (end <= 1) return null;
    return authority.slice(1, end);
  }
  if (/^[^:]+:[^:]+:/.test(authority)) return null; // unbracketed IPv6 is not a host:port candidate
  const colon = authority.lastIndexOf(":");
  if (colon >= 0) {
    const port = authority.slice(colon + 1);
    if (!port || !/^[0-9]+$/.test(port)) return null;
    return authority.slice(0, colon);
  }
  return authority;
}

function isLoopbackHost(host: string): boolean {
  const normalized = host.toLowerCase().replace(/^\[|\]$/g, "").replace(/\.$/, "");
  return normalized === "localhost" || normalized === "127.0.0.1" || normalized === "::1" || normalized.startsWith("127.");
}

function isWindowsDrivePath(input: string): boolean {
  return /^[A-Za-z]:[\\/]/.test(input);
}

function hasWhitespace(input: string): boolean {
  return /\s/.test(input);
}

function buildSearchDecision(template: string, query: string): AddressDecision {
  const built = buildSearchUrl(template, query);
  if (!built.ok) return { kind: "error", reason: built.reason };
  return { kind: "search", url: built.url.href, query };
}

export function classifyAddressInput(raw: string, searchTemplate = DEFAULT_SEARCH_TEMPLATE): AddressDecision {
  const trimmed = raw.trim();
  if (!trimmed) return { kind: "error", reason: "empty" };
  if (/[\u0000-\u001f\u007f]/.test(trimmed)) return { kind: "error", reason: "control" };
  if (trimmed.length > MAX_URL_LENGTH) return { kind: "error", reason: "too-long" };
  if (
    trimmed.startsWith("/") || trimmed.startsWith("\\") || trimmed.startsWith("./") ||
    trimmed.startsWith("../") || trimmed.startsWith("~/") || isWindowsDrivePath(trimmed)
  ) {
    return { kind: "error", reason: "file-path" };
  }
  const scheme = explicitSchemeOf(trimmed);
  // `host:port` must not be mistaken for a URL scheme; only an actual scheme
  // followed by `://` or a known disallowed scheme is explicit.
  const looksHostPort = scheme !== null && looksLikeHostPort(trimmed);
  if (scheme && !looksHostPort) {
    if (scheme === "http" || scheme === "https") {
      const validated = validateWebUrl(trimmed);
      if (!validated.ok) return { kind: "error", reason: validated.reason };
      return { kind: "navigate", url: validated.url.href };
    }
    if (knownDisallowedScheme(scheme) || trimmed.slice(scheme.length).startsWith("://") || !looksHostPort) {
      return { kind: "error", reason: "unsupported-scheme" };
    }
  }
  if (hasWhitespace(trimmed)) return buildSearchDecision(searchTemplate, trimmed);
  const host = hostFromCandidate(trimmed);
  if (!host) return { kind: "error", reason: "invalid" };
  const hostHasDot = host.includes(".");
  const hostIsLocal = isLoopbackHost(host);
  const singleLabelWithPort = !hostHasDot && !hostIsLocal && looksLikeHostPort(trimmed);
  if (!hostHasDot && !hostIsLocal && !singleLabelWithPort) return buildSearchDecision(searchTemplate, trimmed);
  const authority = trimmed.split(/[/?#]/, 1)[0] ?? trimmed;
  if (authority.includes("@")) return { kind: "error", reason: "credentials" };
  const candidate = `${hostIsLocal ? "http" : "https"}://${trimmed}`;
  const validated = validateWebUrl(candidate);
  if (!validated.ok) return { kind: "error", reason: validated.reason };
  return { kind: "navigate", url: validated.url.href };
}

export function validateSearchTemplate(template: string): { ok: true; url: URL } | { ok: false; reason: AddressErrorReason } {
  const trimmed = template.trim();
  if (!trimmed || trimmed.length > MAX_SEARCH_TEMPLATE_LENGTH) return { ok: false, reason: "search-template" };
  if (/[\u0000-\u001f\u007f]/.test(trimmed)) return { ok: false, reason: "search-template" };
  if (trimmed.split("{query}").length !== 2) return { ok: false, reason: "search-template" };
  if (trimmed.replace("{query}", "").includes("{") || trimmed.replace("{query}", "").includes("}")) {
    return { ok: false, reason: "search-template" };
  }
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return { ok: false, reason: "search-template" };
  }
  if (parsed.protocol !== "https:") return { ok: false, reason: "search-template" };
  if (parsed.username || parsed.password) return { ok: false, reason: "search-template" };
  if (parsed.hash) return { ok: false, reason: "search-template" };
  const query = parsed.search.slice(1);
  if (!query) return { ok: false, reason: "search-template" };
  let found = false;
  let placeholders = 0;
  for (const segment of query.split("&")) {
    const eq = segment.indexOf("=");
    const value = eq >= 0 ? segment.slice(eq + 1) : "";
    if (value === "{query}") found = true;
    placeholders += value.split("{query}").length - 1;
  }
  if (!found || placeholders !== 1) return { ok: false, reason: "search-template" };
  if (isReservedAddress(parsed)) return { ok: false, reason: "reserved-address" };
  return { ok: true, url: parsed };
}

/** Encode once, matching Rust `urlencoding::encode` (unreserved A-Za-z0-9-_.~). */
export function encodeQueryValue(value: string): string {
  return encodeURIComponent(value).replace(/[!'()*]/g, (ch) => `%${ch.charCodeAt(0).toString(16).toUpperCase()}`);
}

export function buildSearchUrl(
  template: string,
  query: string,
): { ok: true; url: URL } | { ok: false; reason: AddressErrorReason } {
  if (/[\u0000-\u001f\u007f]/.test(query)) return { ok: false, reason: "control" };
  if (!query.trim()) return { ok: false, reason: "empty" };
  if (query.length > MAX_QUERY_LENGTH) return { ok: false, reason: "too-long" };
  const templateCheck = validateSearchTemplate(template);
  if (!templateCheck.ok) return templateCheck;
  const filled = template.trim().replace("{query}", () => encodeQueryValue(query));
  const validated = validateWebUrl(filled);
  if (!validated.ok) return validated;
  return { ok: true, url: validated.url };
}

export function knownSearchEngine(template: string): SearchEngineId {
  if (template === DEFAULT_SEARCH_TEMPLATE) return "bing";
  if (template === GOOGLE_SEARCH_TEMPLATE) return "google";
  if (template === DUCKDUCKGO_SEARCH_TEMPLATE) return "duckduckgo";
  return "custom";
}

export function normalizeUrlKey(raw: string): string | null {
  const validated = validateWebUrl(raw);
  if (!validated.ok) return null;
  const url = new URL(validated.url.href);
  url.hash = "";
  return url.href;
}

export function displayHost(raw: string | null | undefined): string {
  if (!raw) return "";
  try {
    return new URL(raw).hostname.toLowerCase();
  } catch {
    return "";
  }
}

export function urlScheme(raw: string): string {
  try {
    return new URL(raw).protocol;
  } catch {
    return "";
  }
}

/** True when an address is plain HTTP and must stay marked "不安全". */
export function isInsecureHttp(raw: string | null | undefined): boolean {
  if (!raw) return false;
  try {
    return new URL(raw).protocol === "http:";
  } catch {
    return false;
  }
}

/** Address bar label for a committed URL: domain kept visible, non-ASCII IDN shown in ASCII. */
export function formatAddressForDisplay(raw: string | null | undefined): string {
  if (!raw) return "";
  return raw;
}

/** Normalized status-line/domain hint (ASCII host, no credentials). */
export function hostLabel(raw: string | null | undefined): string {
  return displayHost(raw).replace(/^www\./, "");
}

export function sanitizeDownloadFilename(raw: string): string {
  let cleaned = (raw.split(/[\\/]/).pop() ?? raw).trim();
  cleaned = cleaned.replace(/[\u0000-\u001f\u007f<>:"|?*]/g, "");
  cleaned = cleaned.replace(/^[. ]+|[. ]+$/g, "");
  if (!cleaned) cleaned = "download";
  const reserved = /^(CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])(\..*)?$/i;
  if (reserved.test(cleaned)) cleaned = `_${cleaned}`;
  if (cleaned.length > 160) {
    const dot = cleaned.lastIndexOf(".");
    const ext = dot > 0 ? cleaned.slice(dot + 1).slice(0, 16) : "";
    cleaned = ext ? `${cleaned.slice(0, 150)}.${ext}` : cleaned.slice(0, 160);
  }
  return cleaned;
}
