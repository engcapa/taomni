import { invoke } from "@tauri-apps/api/core";
import { fields, time, uuid } from "./workerOperation";

export type ImportPhase = "running" | "cancelling" | "interrupted" | "failed" | "completed" | "cancelled";
export type ImportSource = "auto" | "claude" | "codex";
export interface UsageScanReport {
  filesScanned: number;
  recordsUpserted: number;
  cancelled: boolean;
  malformedLinesSkipped?: number;
  partialLinesDeferred?: number;
  symlinksSkipped?: number;
}

export interface ImportProgress {
  ticket: string;
  requestId: string;
  phase: ImportPhase;
  provider: ImportSource;
  batches: number;
  committedBytes: string;
  updatedAtMs: number;
  report: UsageScanReport;
}

export interface UsageScanState {
  requestId: string;
  directory: string;
  phase: ImportPhase;
  epoch: number;
  windowLabel: string;
  report?: UsageScanReport;
  cancelFailed?: boolean;
  waiting?: boolean;
  cancelPending?: boolean;
  sourceChanged?: boolean;
  continuation?: boolean;
}

export function activeImport(phase?: ImportPhase) {
  return phase === "running" || phase === "cancelling";
}
export function resumable(phase?: ImportPhase) {
  return phase === "interrupted" || phase === "cancelled" || phase === "failed";
}

const count = (value?: number) => typeof value === "number" && Number.isSafeInteger(value) && value >= 0;

export function validReport(value: UsageScanReport | undefined, legacy = false): value is UsageScanReport {
  return !!value && count(value.filesScanned) && count(value.recordsUpserted) && typeof value.cancelled === "boolean"
    && ((legacy && fields(value, 3)) || (fields(value, 6) && count(value.malformedLinesSkipped)
      && count(value.partialLinesDeferred) && count(value.symlinksSkipped)));
}

export function validProgress(value: ImportProgress) {
  return fields(value, 8) && uuid(value.ticket) && typeof value.requestId === "string"
    && /^[a-zA-Z0-9_.:-]{1,256}$/.test(value.requestId) && count(value.batches)
    && typeof value.committedBytes === "string" && /^(?:0|[1-9][0-9]{0,19})$/.test(value.committedBytes)
    && (value.committedBytes === "0") === (value.batches === 0)
    && BigInt(value.committedBytes) <= 18446744073709551615n && time(value.updatedAtMs)
    && ["auto", "claude", "codex"].includes(value.provider)
    && (activeImport(value.phase) || resumable(value.phase) || value.phase === "completed")
    && validReport(value.report) && (value.batches > 0 || value.report.recordsUpserted === 0)
    && (value.phase === "failed" || value.report.cancelled === (value.phase === "cancelled"));
}

export async function importStatus(generation: string, windowLabel: string) {
  const reply = await invoke<{ generation: string; windowLabel: string; job: ImportProgress | null }>(
    "orchestration_usage_import_status", { generation });
  if (!fields(reply, 3) || reply.generation !== generation || reply.windowLabel !== windowLabel
    || (reply.job !== null && !validProgress(reply.job))) throw new Error();
  return reply.job;
}

export const validReview = (value?: string) => typeof value === "string" && /^[0-9a-f]{64}$/.test(value);

export async function verifyDirectory(generation: string, windowLabel: string, directory: string) {
  const requestId = crypto.randomUUID();
  const reply = await invoke<{ generation: string; windowLabel: string; requestId: string; review: string }>(
    "orchestration_usage_import_directory", { generation, requestId, directory });
  if (!fields(reply, 4) || reply.generation !== generation || reply.windowLabel !== windowLabel
    || reply.requestId !== requestId || !validReview(reply.review)) throw new Error();
  return reply.review;
}
