import { fields, time, uuid } from "./workerOperation";

export interface ProviderLimit {
  revision: string;
  phase: "waiting" | "review" | "armed" | "checking" | "reading";
  cause: "unknown" | "quota" | "rate" | "resourceQuota";
  source: "messages" | "responses" | "generateContent";
  observedAtMs: number;
  retryAtMs: number | null;
  expiresAtMs: number | null;
}

export function validLimit(value: ProviderLimit | null | undefined, provider: string, broker?: boolean) {
  if (value === undefined || value === null) return true;
  if (!broker || !fields(value, 7) || !uuid(value.revision)
    || value.source !== (provider === "codex" ? "responses" : provider === "google-gemini" ? "generateContent" : "messages")
    || (provider === "google-gemini"
      ? !["unknown", "resourceQuota"].includes(value.cause)
      : !["unknown", "quota", "rate"].includes(value.cause) || value.phase === "reading")
    || !["waiting", "review", "armed", "checking", "reading"].includes(value.phase)
    || !time(value.observedAtMs)
    || (value.retryAtMs !== null && (!time(value.retryAtMs) || value.retryAtMs <= value.observedAtMs))) return false;
  if (provider === "google-gemini" && value.phase !== "waiting"
    && (value.retryAtMs ?? value.observedAtMs) > Date.now()) return false;
  if (value.phase === "armed") return value.expiresAtMs !== null && time(value.expiresAtMs)
    && value.expiresAtMs > (value.retryAtMs ?? value.observedAtMs) && value.expiresAtMs <= Date.now() + 5 * 60_000;
  return value.expiresAtMs === null;
}

export type RecheckReceipt = { allow: boolean; slotRef: string; review: string };
