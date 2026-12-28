export interface PtyPreset {
  id: string;
  name: string;
  version: string;
  peerRef: string;
}

const digest = (s: unknown): s is string => typeof s === "string" && /^[a-f0-9]{64}$/.test(s);
const safe = (v: string) => !/[\u0000-\u0008\u000b-\u001f\u007f-\u009f\u200b-\u200f\u2028-\u202e\u2066-\u2069\ufeff]/.test(v);
const secret = /-----begin |sk-ant-|sk-proj-|ghp_|github_pat_|xoxb-|bearer |lease-|password=|api_key=/i;
const size = (v: string) => new TextEncoder().encode(v).length;

export function validPrompt(text: string) {
  return !!text && text === text.trim() && size(text) <= 1024 && safe(text)
    && !/^[!\/@:#>-]|[\t\n]/.test(text) && !secret.test(text);
}

export function readPtyPresets(rows: unknown): PtyPreset[] {
  if (!Array.isArray(rows) || rows.length > 37) return [];
  const seen = new Set<string>();
  for (const row of rows) {
    if (!row || Object.keys(row).length !== 4 || !digest(row.peerRef) || seen.has(row.id)
      || typeof row.id !== "string" || !/^[a-z0-9][a-z0-9-]{0,63}$/.test(row.id)
      || typeof row.name !== "string" || !/^[a-zA-Z0-9 ._-]{1,96}$/.test(row.name)
      || typeof row.version !== "string" || !/^[a-zA-Z0-9][a-zA-Z0-9.+_-]{0,95}$/.test(row.version)) return [];
    seen.add(row.id);
  }
  return rows;
}

export type PtyTarget = { taskId: string; dispatchId: string; generation: string; preset: PtyPreset };
export type PtyAction = "send" | "accept" | "fail";

interface Base {
  taskId: string;
  dispatchId: string;
  generation: string;
  agentId: string;
  version: string;
  review: string;
}

export interface PtyFrame extends Base {
  status: "waiting" | "sending" | "written" | "exited" | "unknown";
  expiresAtMs: number;
  text: string;
  bytes: number;
  truncated: boolean;
  hints: number;
  canSend: boolean;
  prompt: string | null;
  written: boolean;
  exitCode: number | null;
  canAccept: boolean;
}

interface Receipt extends Base {
  status: string;
  operationId?: string;
  outcome?: string;
}

function sameTarget(report: Base, target: PtyTarget) {
  return !!report && report.generation === target.generation && report.dispatchId === target.dispatchId
    && report.taskId === target.taskId && report.agentId === "pty:" + target.preset.id
    && report.version === target.preset.version && digest(report.review);
}

export function validFrame(view: PtyFrame, target: PtyTarget): boolean {
  if (!sameTarget(view, target) || !Number.isSafeInteger(view.expiresAtMs)
    || view.expiresAtMs < 0 || view.expiresAtMs > 8_640_000_000_000_000
    || typeof view.text !== "string" || !safe(view.text) || secret.test(view.text) || size(view.text) > 16384
    || !Number.isSafeInteger(view.bytes) || view.bytes < 0 || view.bytes > 16 * 1024 * 1024
    || !Number.isSafeInteger(view.hints) || view.hints < 0 || view.hints > view.bytes
    || typeof view.truncated !== "boolean" || typeof view.written !== "boolean" || typeof view.canSend !== "boolean"
    || !["waiting", "sending", "written", "exited", "unknown"].includes(view.status)) return false;
  if (view.canSend ? (view.status !== "waiting" || !view.text.trim() || typeof view.prompt !== "string"
    || !validPrompt(view.prompt)) : view.prompt !== null) return false;
  if (view.status === "exited") {
    return view.exitCode !== null && Number.isInteger(view.exitCode) && view.exitCode >= 0 && view.exitCode <= 255
      && view.canAccept === (view.written && view.exitCode === 0);
  }
  return view.exitCode === null && view.canAccept === false && view.written === (view.status === "written");
}

export function matchesDecision(raw: unknown, target: PtyTarget, frame: PtyFrame, action: PtyAction) {
  const value = raw as Receipt;
  if (!sameTarget(value, target) || value.review !== frame.review) return false;
  if (action === "send") return frame.canSend && value.status === "written"
    && typeof value.operationId === "string" && /^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/.test(value.operationId);
  return frame.status === "exited" && value.status === "reportAccepted" && (action === "fail"
    ? value.outcome === "failed" : frame.canAccept && value.outcome === "succeeded");
}
