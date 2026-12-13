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

const recentFingerprints = new Map<string, number>();
const reportTimestamps: number[] = [];
const installedWindows = new WeakSet<Window>();

function truncate(value: string, maxChars: number): string {
  const normalized = value.trim();
  if (normalized.length <= maxChars) return normalized;
  return `${normalized.slice(0, maxChars)}…`;
}

function extractErrorFields(error: unknown): { name: string; message: string; stack: string } {
  if (error instanceof Error) {
    return {
      name: truncate(error.name || "Error", MAX_NAME_CHARS),
      message: truncate(error.message || String(error), MAX_MESSAGE_CHARS),
      stack: truncate(error.stack ?? "", MAX_STACK_CHARS),
    };
  }
  if (error && typeof error === "object") {
    const rec = error as Record<string, unknown>;
    const name = typeof rec.name === "string" && rec.name ? rec.name : "Error";
    const message = typeof rec.message === "string" && rec.message ? rec.message : safeStringify(error);
    const stack = typeof rec.stack === "string" ? rec.stack : "";
    return {
      name: truncate(name, MAX_NAME_CHARS),
      message: truncate(message, MAX_MESSAGE_CHARS),
      stack: truncate(stack, MAX_STACK_CHARS),
    };
  }
  return {
    name: "Error",
    message: truncate(String(error ?? "Unknown error"), MAX_MESSAGE_CHARS),
    stack: "",
  };
}

function safeStringify(value: unknown): string {
  try {
    return JSON.stringify(value) ?? String(value);
  } catch {
    return String(value);
  }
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
    const componentStack = truncate(input.componentStack ?? "", MAX_STACK_CHARS);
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
export function installGlobalErrorHandlers(target: Window | undefined = typeof window !== "undefined" ? window : undefined): void {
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
