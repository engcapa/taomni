import { catalogPins } from "./agentCatalog";
import { fields, uuid } from "./workerOperation";

export interface PtyPreset {
  id: string;
  name: string;
  version: string;
  peerRef: string;
  maxInputs?: number;
  viewport?: true;
  captureBytes?: 65536;
}

const digest = (s: unknown): s is string => typeof s === "string" && /^[a-f0-9]{64}$/.test(s);
const safe = (v: string) => !/[\u0000-\u0008\u000b-\u001f\u007f-\u009f\u061c\u200b-\u200f\u2028-\u202e\u2060-\u206f\ud800-\udfff\ufeff]/u.test(v);
const secret = /-----begin |sk-ant-|sk-proj-|ghp_|github_pat_|xoxb-|bearer |lease-|password=|api_key=/i;
const size = (v: string) => new TextEncoder().encode(v).length;

export function displayText(text: string) {
  return typeof text === "string" && safe(text) && !secret.test(text);
}

export function validPrompt(text: string) {
  return !!text && text === text.trim() && size(text) <= 1024 && safe(text)
    && !/^[!\/@:#>-]|[\t\n]/.test(text) && !secret.test(text);
}

export function readPtyPresets(rows: unknown): PtyPreset[] {
  if (!Array.isArray(rows) || rows.length > 37) return [];
  const seen = new Set<string>();
  const bindings = new Set<string>();
  for (const row of rows) {
    if (!row || typeof row !== "object" || Array.isArray(row)) return [];
    const pin = catalogPins.get(row.id);
    if (pin?.[1] !== "pty" || pin[0] !== row.name
      || Object.keys(row).length !== 4 + Number(row.maxInputs !== undefined)
      + Number(row.viewport !== undefined) + Number(row.captureBytes !== undefined)
      || (row.captureBytes !== undefined && (row.captureBytes !== 65536 || row.viewport !== true))
      || (row.viewport !== undefined && row.viewport !== true)
      || (row.maxInputs !== undefined && (!Number.isInteger(row.maxInputs) || row.maxInputs < 2 || row.maxInputs > 8))
      || seen.has(row.id) || !digest(row.peerRef) || /^0+$/.test(row.peerRef) || bindings.has(row.peerRef)
      || typeof row.version !== "string" || !/^[a-zA-Z0-9][a-zA-Z0-9.+_-]{0,95}$/.test(row.version)) return [];
    seen.add(row.id);
    bindings.add(row.peerRef);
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
  peerRef: string;
  maxInputs: number;
}

export interface PtyViewport {
  rows: string[];
  columns: 120;
  cursorRow: number;
  cursorColumn: number;
  cursorVisible: boolean;
  alternate: boolean;
}

export interface PtyShellHint {
  phase: "promptStart" | "commandStart" | "outputStart" | "commandEnd";
  ordinal: number;
}

export interface PtyFrame extends Base {
  shellHint?: PtyShellHint;
  viewport?: PtyViewport;
  status: "waiting" | "sending" | "written" | "exited" | "unknown";
  expiresAtMs: number;
  text: string;
  bytes: number;
  truncated: boolean;
  hints: number;
  canSend: boolean;
  canPropose: boolean;
  writtenCount: number;
  turnNano: string | null;
  prompt: string | null;
  written: boolean;
  exitCode: number | null;
  canAccept: boolean;
}

interface Receipt extends Base {
  status: string;
  operationId?: string;
  outcome?: string;
  ordinal?: number;
  writtenCount?: number;
}

export function samePtySession(report: Omit<Base, "review">, target: PtyTarget) {
  return !!report && report.generation === target.generation && report.dispatchId === target.dispatchId
    && report.taskId === target.taskId && report.agentId === "pty:" + target.preset.id
    && report.version === target.preset.version
    && report.peerRef === target.preset.peerRef && report.maxInputs === (target.preset.maxInputs ?? 1);
}

function sameTarget(report: Base, target: PtyTarget) {
  return samePtySession(report, target) && digest(report.review);
}

interface Proposal {
  previous: PtyFrame;
  prompt: string;
}

function validViewport(view: PtyFrame, preset: PtyPreset) {
  const grid = view.viewport;
  if (!preset.viewport) return grid === undefined;
  if (!grid || Object.keys(grid).length !== 6 || !Array.isArray(grid.rows)
    || grid.rows.length !== 32 || grid.columns !== 120
    || !Number.isInteger(grid.cursorRow) || grid.cursorRow < 1 || grid.cursorRow > 32
    || !Number.isInteger(grid.cursorColumn) || grid.cursorColumn < 1 || grid.cursorColumn > grid.columns
    || typeof grid.cursorVisible !== "boolean" || typeof grid.alternate !== "boolean") return false;
  let total = 0;
  let visible = false;
  for (const row of grid.rows) {
    if (typeof row !== "string" || row.length > 3072 || !safe(row) || /[\t\n]/.test(row)
      || secret.test(row) || /[\x20-\x7e]{121}/.test(row)) return false;
    const bytes = size(row);
    if (bytes > 3072 || (total += bytes) > 32768) return false;
    if (row.trim()) visible = true;
  }
  return visible || (!view.canSend && !view.canPropose);
}

function sameViewport(a?: PtyViewport, b?: PtyViewport) {
  return a && b ? a.alternate === b.alternate && a.cursorVisible === b.cursorVisible
    && a.cursorRow === b.cursorRow && a.cursorColumn === b.cursorColumn && a.columns === b.columns
    && a.rows.length === b.rows.length && a.rows.every((line, i) => line === b.rows[i]) : a === b;
}

function validShellHint(view: PtyFrame) {
  if (!Object.prototype.hasOwnProperty.call(view, "shellHint")) return view.shellHint === undefined;
  const hint = view.shellHint;
  if (!hint || typeof hint !== "object" || Array.isArray(hint)) return false;
  const keys = Object.keys(hint);
  return keys.length === 2 && keys.includes("phase") && keys.includes("ordinal")
    && ["promptStart", "commandStart", "outputStart", "commandEnd"].includes(hint.phase)
    && Number.isSafeInteger(hint.ordinal) && hint.ordinal > 0 && hint.ordinal <= view.hints;
}

function samePreview(view: PtyFrame, { previous, prompt }: Proposal) {
  return previous.canPropose && view.canSend && view.status === "written"
    && view.prompt === prompt && previous.review !== view.review
    && view.writtenCount === previous.writtenCount && view.turnNano === previous.turnNano
    && view.bytes === previous.bytes && view.hints === previous.hints
    && view.shellHint?.ordinal === previous.shellHint?.ordinal
    && view.shellHint?.phase === previous.shellHint?.phase
    && view.truncated === previous.truncated && view.text === previous.text
    && sameViewport(view.viewport, previous.viewport);
}

export function validFrame(view: PtyFrame, target: PtyTarget, proposal?: Proposal, objective?: string): boolean {
  if (!sameTarget(view, target)
    || !fields(view, 22 + Number(Object.hasOwn(view, "viewport")) + Number(Object.hasOwn(view, "shellHint")))
    || !validViewport(view, target.preset) || !Number.isSafeInteger(view.expiresAtMs)
    || view.expiresAtMs < 0 || view.expiresAtMs > Date.now() + 60_000
    || !Number.isInteger(view.writtenCount) || view.writtenCount < 0 || view.writtenCount > view.maxInputs
    || (view.turnNano !== null && (typeof view.turnNano !== "string" || !/^[1-9][0-9]{0,37}$/.test(view.turnNano)))
    || typeof view.canPropose !== "boolean" || (view.written && !view.writtenCount)
    || (view.status === "waiting" && view.writtenCount !== 0)
    || typeof view.text !== "string" || !safe(view.text) || secret.test(view.text) || size(view.text) > 16384
    || !Number.isSafeInteger(view.bytes) || view.bytes < 0 || view.bytes > 16 * 1024 * 1024
    || !Number.isSafeInteger(view.hints) || view.hints < 0 || view.hints > view.bytes || !validShellHint(view)
    || typeof view.truncated !== "boolean" || typeof view.written !== "boolean" || typeof view.canSend !== "boolean"
    || !["waiting", "sending", "written", "exited", "unknown"].includes(view.status)) return false;
  if (view.canSend || view.canPropose) {
    if (!view.text.trim() || view.writtenCount >= view.maxInputs || (view.canSend && view.canPropose)) return false;
  }
  if (view.canPropose && view.status !== "written") return false;
  if (view.canSend ? (typeof view.prompt !== "string" || !validPrompt(view.prompt)) : view.prompt !== null) return false;
  // The first prompt is the approved objective, verbatim. Only a separate
  // follow-up preview can authorize a different line on this dispatch.
  if (proposal ? !samePreview(view, proposal)
    : (view.canSend && (view.status !== "waiting" || view.prompt !== objective))) return false;
  if (view.status === "exited") {
    return view.exitCode !== null && Number.isInteger(view.exitCode) && view.exitCode >= 0 && view.exitCode <= 255
      && view.canAccept === (view.written && view.exitCode === 0);
  }
  return view.exitCode === null && view.canAccept === false && view.written === (view.status === "written");
}

export function matchesDecision(raw: unknown, target: PtyTarget, frame: PtyFrame, action: PtyAction) {
  const value = raw as Receipt;
  if (!fields(value, 11) || !sameTarget(value, target) || !sameTarget(frame, target) || value.review !== frame.review) return false;
  if (action === "send") return frame.canSend && value.status === "written" && value.ordinal === frame.writtenCount + 1
    && uuid(value.operationId);
  return value.writtenCount === frame.writtenCount && frame.status === "exited" && value.status === "reportAccepted" && (action === "fail"
    ? value.outcome === "failed" : frame.canAccept && value.outcome === "succeeded");
}
