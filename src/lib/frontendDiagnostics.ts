import { invoke } from "@tauri-apps/api/core";

export type FrontendErrorPhase = "startup" | "ui" | "plugin" | "window" | "promise";

export interface FrontendErrorReportInput {
  phase: FrontendErrorPhase;
  error: unknown;
  componentStack?: string;
  pluginSlug?: string;
}

const DEDUP_WINDOW_MS = 10_000;
const RATE_WINDOW_MS = 60_000;
const MAX_REPORTS_PER_MINUTE = 10;
const MAX_NAME_CHARS = 128;
const MAX_MESSAGE_CHARS = 512;
const MAX_STACK_CHARS = 2048;

const SAFE_TOKEN_RE = /^[A-Za-z0-9_.:-]{1,64}$/;
const SAFE_NAME_RE = /^[A-Za-z0-9_.$ -]{1,64}$/;
const SENSITIVE_QUERY_RE =
  /([?&;])(access_token|id_token|refresh_token|api[_-]?key|token|secret|password|passwd|pwd|auth(?:orization)?|sig(?:nature)?|session(?:_id)?|cookie|credential|private_key|jwt|bearer|key|code)=([^&#\s"'<>)]*)/gi;
const URL_CREDENTIAL_RE = /\b([a-z][a-z0-9+.-]{1,15}:\/\/)([^\s/@"'<>]+@)/gi;
const BEARER_OR_BASIC_RE = /\b(Bearer|Basic)\s+([^\s"',;)}\]]+)/gi;
const AUTH_HEADER_RE =
  /\b(Authorization|Proxy-Authorization|Cookie|Set-Cookie|X-Api-Key)\s*:\s*([^\r\n,;"']+)/gi;

const THREW = Symbol("threw");

const recentFingerprints = new Map<string, number>();
const reportTimestamps: number[] = [];
const installedWindows = new WeakSet<Window>();

function isPathStopChar(ch: string): boolean {
  return (
    ch === "\r"
    || ch === "\n"
    || ch === "\t"
    || ch === '"'
    || ch === "'"
    || ch === ")"
    || ch === "]"
    || ch === "}"
    || ch === ";"
    || ch === ","
    || ch === ">"
    || ch === "<"
    || ch === "?"
    || ch === "#"
    || ch === "="
  );
}

function isSimpleEndChar(ch: string): boolean {
  return (
    ch === "/"
    || ch === "\\"
    || /\s/.test(ch)
    || ch === ":"
    || isPathStopChar(ch)
  );
}

function matchHomePrefixAt(input: string, pos: number): { len: number; sep: "/" | "\\" } | null {
  const rest = input.slice(pos);
  if (rest.startsWith("/home/")) return { len: 6, sep: "/" };
  if (rest.startsWith("/Users/")) return { len: 7, sep: "/" };
  // Windows drive letter + / or \ + Users (case-insensitive) + / or \
  if (
    rest.length >= 9
    && /^[A-Za-z]:[/\\]users[/\\]/i.test(rest.slice(0, 9))
  ) {
    const firstSep = rest[2];
    const secondSep = rest[8];
    return { len: 9, sep: firstSep === "\\" || secondSep === "\\" ? "\\" : "/" };
  }
  return null;
}

function findHomeUserEnd(input: string, after: number): { end: number; consumedSep: boolean } {
  const maxScan = Math.min(input.length, after + 96);
  // First check if a path separator terminates a username (supporting spaces/CJK/percent-encoding)
  // without crossing stop characters, colons, or whitespace right before the separator.
  let hasNonSpace = false;
  for (let i = after; i < maxScan; i += 1) {
    const ch = input[i];
    if (ch === "/" || ch === "\\") {
      if (hasNonSpace && i > after && !/\s/.test(input[i - 1])) {
        return { end: i, consumedSep: true };
      }
      break;
    }
    if (ch === ":" || isPathStopChar(ch)) {
      break;
    }
    if (!/\s/.test(ch)) {
      hasNonSpace = true;
    }
  }

  // Fallback: single-token username up to whitespace or delimiter.
  let i = after;
  while (i < input.length && !isSimpleEndChar(input[i])) {
    i += 1;
  }
  const consumedSep = i < input.length && (input[i] === "/" || input[i] === "\\");
  return { end: i, consumedSep };
}

function redactUserHomePaths(input: string): string {
  let out = "";
  let cursor = 0;
  while (cursor < input.length) {
    const prefix = matchHomePrefixAt(input, cursor);
    if (!prefix) {
      out += input[cursor];
      cursor += 1;
      continue;
    }
    const after = cursor + prefix.len;
    const { end, consumedSep } = findHomeUserEnd(input, after);
    if (end === after) {
      // Empty username segment (e.g. "/home/ ..."): emit prefix and keep scanning!
      out += input.slice(cursor, after);
      cursor = after;
      continue;
    }
    if (consumedSep) {
      out += prefix.sep === "\\" ? "~\\" : "~/";
      cursor = end + 1;
    } else {
      out += "~";
      cursor = end;
    }
  }
  return out;
}

export function sanitizeDiagnosticText(value: string): string {
  if (!value) return "";
  let out = value;
  // Redact URL userinfo credentials first so user/password never leak.
  out = out.replace(URL_CREDENTIAL_RE, "$1[redacted]@");
  // Redact sensitive query parameter values.
  out = out.replace(SENSITIVE_QUERY_RE, "$1$2=[redacted]");
  // Redact auth headers and bearer/basic tokens.
  out = out.replace(AUTH_HEADER_RE, "$1: [redacted]");
  out = out.replace(BEARER_OR_BASIC_RE, "$1 [redacted]");
  // Redact OS user home paths across Linux, macOS, Windows (any drive), and file URLs.
  out = redactUserHomePaths(out);
  return out;
}

function truncate(value: string, maxChars: number): string {
  const normalized = value.trim();
  if (normalized.length <= maxChars) return normalized;
  return `${normalized.slice(0, maxChars)}…`;
}

function safeReadProperty(target: object, key: string): unknown {
  try {
    return (target as Record<string, unknown>)[key];
  } catch {
    return THREW;
  }
}

function readSafeToken(value: unknown): string | null {
  if (typeof value === "number" && Number.isFinite(value)) {
    return String(value);
  }
  if (typeof value === "string") {
    const trimmed = value.trim();
    if (SAFE_TOKEN_RE.test(trimmed)) return trimmed;
  }
  return null;
}

function readSafeErrorName(target: object): { name: string; threw: boolean } {
  const rawName = safeReadProperty(target, "name");
  if (rawName === THREW) return { name: "Error", threw: true };
  if (typeof rawName === "string") {
    const trimmed = rawName.trim();
    if (trimmed && SAFE_NAME_RE.test(trimmed)) {
      return { name: trimmed, threw: false };
    }
  }
  const ctor = safeReadProperty(target, "constructor");
  if (ctor === THREW) return { name: "Error", threw: true };
  if (typeof ctor === "function") {
    const ctorName = safeReadProperty(ctor, "name");
    if (
      typeof ctorName === "string"
      && ctorName
      && ctorName !== "Object"
      && SAFE_NAME_RE.test(ctorName)
    ) {
      return { name: ctorName, threw: false };
    }
  }
  return { name: target instanceof Error ? "Error" : "NonErrorRejection", threw: false };
}

function extractErrorFields(error: unknown): { name: string; message: string; stack: string } {
  if (error instanceof Error) {
    const { name, threw: nameThrew } = readSafeErrorName(error);
    const rawMsg = safeReadProperty(error, "message");
    const rawStack = safeReadProperty(error, "stack");
    const code = readSafeToken(safeReadProperty(error, "code"));
    const status = readSafeToken(safeReadProperty(error, "status") ?? safeReadProperty(error, "statusCode"));

    let message = "";
    if (rawMsg === THREW) {
      message = "[unreadable error message]";
    } else if (typeof rawMsg === "string" && rawMsg.trim()) {
      message = sanitizeDiagnosticText(rawMsg);
    } else {
      const details: string[] = [];
      if (code) details.push(`code=${code}`);
      if (status) details.push(`status=${status}`);
      if (nameThrew) details.push("unreadable-property");
      message = details.length > 0 ? `${name} (${details.join(", ")})` : name;
    }

    const stack =
      rawStack === THREW
        ? ""
        : typeof rawStack === "string"
          ? sanitizeDiagnosticText(rawStack)
          : "";

    return {
      name: truncate(sanitizeDiagnosticText(name), MAX_NAME_CHARS),
      message: truncate(message, MAX_MESSAGE_CHARS),
      stack: truncate(stack, MAX_STACK_CHARS),
    };
  }

  if (error && typeof error === "object") {
    const { name, threw: nameThrew } = readSafeErrorName(error);
    const rawMsg = safeReadProperty(error, "message");
    const rawStack = safeReadProperty(error, "stack");
    const rawCode = safeReadProperty(error, "code");
    const rawStatus = safeReadProperty(error, "status");
    const rawStatusCode = safeReadProperty(error, "statusCode");
    const rawType = safeReadProperty(error, "type");
    const rawKind = safeReadProperty(error, "kind");

    const anyThrew =
      nameThrew
      || rawMsg === THREW
      || rawStack === THREW
      || rawCode === THREW
      || rawStatus === THREW
      || rawStatusCode === THREW
      || rawType === THREW
      || rawKind === THREW;

    const code = readSafeToken(rawCode);
    const status = readSafeToken(rawStatus) ?? readSafeToken(rawStatusCode);
    const kind = readSafeToken(rawKind) ?? readSafeToken(rawType);

    let message = "";
    if (typeof rawMsg === "string" && rawMsg.trim()) {
      message = sanitizeDiagnosticText(rawMsg);
    } else {
      const parts: string[] = [];
      if (kind) parts.push(`type=${kind}`);
      if (code) parts.push(`code=${code}`);
      if (status) parts.push(`status=${status}`);
      if (anyThrew) parts.push("unreadable-property");
      message =
        parts.length > 0
          ? `Non-error rejection (${parts.join(", ")})`
          : "Non-error rejection";
    }

    const stack =
      typeof rawStack === "string" ? sanitizeDiagnosticText(rawStack) : "";

    return {
      name: truncate(sanitizeDiagnosticText(name), MAX_NAME_CHARS),
      message: truncate(message, MAX_MESSAGE_CHARS),
      stack: truncate(stack, MAX_STACK_CHARS),
    };
  }

  if (typeof error === "string") {
    return {
      name: "Error",
      message: truncate(sanitizeDiagnosticText(error) || "Unknown error", MAX_MESSAGE_CHARS),
      stack: "",
    };
  }

  if (typeof error === "number" || typeof error === "boolean") {
    return {
      name: "Error",
      message: truncate(String(error), MAX_MESSAGE_CHARS),
      stack: "",
    };
  }

  return {
    name: "Error",
    message: "Unknown error",
    stack: "",
  };
}

function allowReport(fingerprint: string, now: number): boolean {
  for (const [key, ts] of recentFingerprints) {
    if (now - ts >= DEDUP_WINDOW_MS) recentFingerprints.delete(key);
  }
  const previous = recentFingerprints.get(fingerprint);
  if (previous !== undefined && now - previous < DEDUP_WINDOW_MS) {
    return false;
  }
  while (reportTimestamps.length > 0 && now - reportTimestamps[0] >= RATE_WINDOW_MS) {
    reportTimestamps.shift();
  }
  if (reportTimestamps.length >= MAX_REPORTS_PER_MINUTE) {
    return false;
  }
  recentFingerprints.set(fingerprint, now);
  reportTimestamps.push(now);
  return true;
}

/**
 * Forward release frontend errors to the bounded native diagnostic log
 * (`frontend-errors.log`). Best-effort, rate-limited, and guaranteed never to
 * throw back into the caller or crash handler.
 */
export function reportFrontendError(input: FrontendErrorReportInput): void {
  try {
    const now = Date.now();
    const { name, message, stack } = extractErrorFields(input.error);
    const componentStack = truncate(
      sanitizeDiagnosticText(input.componentStack ?? ""),
      MAX_STACK_CHARS,
    );
    const pluginSlug = input.pluginSlug ? truncate(input.pluginSlug, 64) : undefined;
    const fingerprint = `${input.phase}|${pluginSlug ?? ""}|${name}|${message}`;
    if (!allowReport(fingerprint, now)) return;

    void invoke("frontend_error_report", {
      phase: input.phase,
      name,
      message,
      stack,
      componentStack,
      pluginSlug: pluginSlug ?? null,
    }).catch(() => {
      // Diagnostic reporting is best-effort and must never fail recovery UI.
    });
  } catch {
    // Ignore synchronous formatting failures.
  }
}

/** Install once per window to record uncaught errors and unhandled promise rejections. */
export function installGlobalErrorHandlers(
  target: Window | undefined = typeof window !== "undefined" ? window : undefined,
): void {
  if (!target || installedWindows.has(target)) return;
  installedWindows.add(target);

  target.addEventListener("error", (event: ErrorEvent) => {
    const payload = event.error ?? (event.message ? new Error(event.message) : "Uncaught window error");
    reportFrontendError({ phase: "window", error: payload });
  });

  target.addEventListener("unhandledrejection", (event: PromiseRejectionEvent) => {
    reportFrontendError({ phase: "promise", error: event.reason ?? "Unhandled promise rejection" });
  });
}

export function resetFrontendDiagnosticsForTests(): void {
  recentFingerprints.clear();
  reportTimestamps.length = 0;
}
